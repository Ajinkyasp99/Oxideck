//! Browsing, sending and receiving files in the home folder.

use crate::hub::Hub;
use crate::protocol::{FileInfo, HubMessage};
use crate::server::{Socket, send};
use anyhow::{Context, Result, bail, ensure};
use aws_lc_rs::digest::{Context as Hasher, SHA256};
use futures_util::{SinkExt, StreamExt};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

const CHUNK: usize = 64 * 1024;

/// Finds a file or folder a device may use. Refuses anything outside `root` and anything hidden,
/// which covers keys and passwords in places like `.ssh` and `.config`. Links are followed first.
fn allowed(root: &Path, path: &str) -> Result<PathBuf> {
    let root = root.canonicalize().context("no home folder")?;
    let relative = Path::new(path);
    ensure!(
        relative
            .components()
            .all(|part| matches!(part, Component::Normal(_))),
        "this path is not allowed"
    );
    let found = root
        .join(relative)
        .canonicalize()
        .context("there is no such file or folder")?;
    let inside = found
        .strip_prefix(&root)
        .context("this path is outside the home folder")?;
    let hidden = |path: &Path| {
        path.iter()
            .any(|part| part.as_encoded_bytes().starts_with(b"."))
    };
    ensure!(
        !hidden(inside) && !hidden(relative),
        "hidden files are not shared"
    );
    Ok(found)
}

pub fn list(root: &Path, path: &str) -> Result<Vec<FileInfo>> {
    let mut files: Vec<_> = fs::read_dir(allowed(root, path)?)
        .context("this folder can't be opened")?
        .flatten()
        .filter_map(|entry| {
            // Names that aren't valid text can't be asked for later, so they are left out.
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.') {
                return None;
            }
            // Follows links, and leaves out broken ones.
            let about = fs::metadata(entry.path()).ok()?;
            if !about.is_dir() && !about.is_file() {
                return None;
            }
            let modified = about.modified().ok()?.duration_since(UNIX_EPOCH);
            Some(FileInfo {
                name,
                folder: about.is_dir(),
                size: about.len(),
                modified: modified.map_or(0, |time| time.as_secs()),
            })
        })
        .collect();
    files.sort_by_cached_key(|file| (!file.folder, file.name.to_lowercase()));
    Ok(files)
}

pub async fn download(mut socket: Socket, hub: &Hub, path: &str) -> Result<()> {
    if let Err(error) = send_file(&mut socket, &hub.places.home, path).await {
        report(&mut socket, &error).await?;
    }
    socket.close(None).await?;
    Ok(())
}

async fn send_file(socket: &mut Socket, root: &Path, path: &str) -> Result<()> {
    let path = allowed(root, path)?;
    ensure!(path.is_file(), "this is not a file");
    let name = path.file_name().context("no name")?.to_string_lossy();
    send_content(socket, &path, name.into_owned()).await
}

/// Sends a file the device may have.
pub async fn send_content(socket: &mut Socket, path: &Path, name: String) -> Result<()> {
    let mut file = tokio::fs::File::open(path)
        .await
        .context("this file can't be opened")?;
    let started = HubMessage::DownloadStarted {
        name,
        size: file.metadata().await?.len(),
    };
    send(socket, &started).await?;

    let mut hasher = Hasher::new(&SHA256);
    let mut chunk = vec![0; CHUNK];
    loop {
        let size = file.read(&mut chunk).await.context("reading failed")?;
        if size == 0 {
            break;
        }
        hasher.update(&chunk[..size]);
        socket.send(Message::binary(chunk[..size].to_vec())).await?;
    }
    let sha256 = finish(hasher);
    send(socket, &HubMessage::DownloadFinished { sha256 }).await?;
    Ok(())
}

pub async fn upload(
    mut socket: Socket,
    hub: &Hub,
    folder: &str,
    name: &str,
    size: u64,
    replace: bool,
) -> Result<()> {
    if let Err(error) =
        receive_file(&mut socket, &hub.places.home, folder, name, size, replace).await
    {
        report(&mut socket, &error).await?;
    }
    socket.close(None).await?;
    Ok(())
}

async fn receive_file(
    socket: &mut Socket,
    root: &Path,
    folder: &str,
    name: &str,
    size: u64,
    replace: bool,
) -> Result<()> {
    check_new_name(name)?;
    let folder_path = allowed(root, folder)?;
    ensure!(folder_path.is_dir(), "this is not a folder");
    let target = folder_path.join(name);
    if exists(&target) {
        ensure!(!target.is_dir(), "a folder already has this name");
        if !replace {
            send(socket, &HubMessage::FileExists).await?;
            return Ok(());
        }
    }

    // Collected under another name, so a broken upload never looks like a finished file. The
    // temporary file deletes itself if anything below fails.
    let part = tempfile::Builder::new()
        .prefix(".oxideck-")
        .suffix(".part")
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o644))
        .tempfile_in(&folder_path)
        .context("this folder can't be written to")?;
    let sha256 = receive_content(socket, part.reopen()?, size).await?;

    if replace {
        part.persist(&target).map_err(|error| error.error)?;
    } else if let Err(error) = part.persist_noclobber(&target) {
        // Someone else created it during the upload.
        ensure!(error.error.kind() == ErrorKind::AlreadyExists, error.error);
        send(socket, &HubMessage::FileExists).await?;
        return Ok(());
    }
    let done = HubMessage::Uploaded {
        path: Path::new(folder).join(name).to_string_lossy().into_owned(),
        sha256,
    };
    send(socket, &done).await?;
    Ok(())
}

/// Tells the device to start, writes what it sends into `file` and returns the SHA-256.
pub async fn receive_content(socket: &mut Socket, file: fs::File, size: u64) -> Result<String> {
    let mut file = tokio::fs::File::from_std(file);
    send(socket, &HubMessage::UploadReady).await?;

    let mut hasher = Hasher::new(&SHA256);
    let mut left = size;
    while left > 0 {
        match socket.next().await.context("the upload was cut off")?? {
            Message::Binary(chunk) => {
                left = left
                    .checked_sub(chunk.len() as u64)
                    .context("more data than announced")?;
                hasher.update(&chunk);
                file.write_all(&chunk).await.context("writing failed")?;
            }
            Message::Close(_) => bail!("the upload was cut off"),
            _ => {}
        }
    }
    file.sync_all().await.context("writing failed")?;
    Ok(finish(hasher))
}

/// Also true for a broken link, which must not be written through.
fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn check_new_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && !name.starts_with('.')
            && !name.contains(['/', '\0'])
            && name.len() <= 255,
        "this file name is not allowed"
    );
    Ok(())
}

fn finish(hasher: Hasher) -> String {
    crate::identity::hex(hasher.finish().as_ref())
}

pub async fn report(socket: &mut Socket, error: &anyhow::Error) -> Result<()> {
    let message = error.to_string();
    send(socket, &HubMessage::Error { message }).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn home() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        for folder in ["Documents", ".ssh"] {
            fs::create_dir(home.path().join(folder)).unwrap();
        }
        fs::write(home.path().join("Documents/a.txt"), "hello").unwrap();
        fs::write(home.path().join(".ssh/id"), "secret").unwrap();
        home
    }

    #[test]
    fn files_in_the_home_folder_are_allowed() {
        let home = home();

        assert!(allowed(home.path(), "").is_ok());
        assert!(allowed(home.path(), "Documents/a.txt").is_ok());
    }

    #[test]
    fn everything_else_is_refused() {
        let home = home();
        symlink("/etc", home.path().join("outside")).unwrap();
        symlink(".ssh", home.path().join("keys")).unwrap();
        symlink("Documents", home.path().join(".link")).unwrap();

        for path in [
            "/etc/passwd",
            "../",
            "Documents/../../x",
            ".ssh",
            ".ssh/id",
            "outside",
            "outside/passwd",
            "keys/id",
            ".link/a.txt",
            "missing",
        ] {
            assert!(allowed(home.path(), path).is_err(), "{path} was allowed");
        }
    }

    #[test]
    fn lists_folders_first_and_leaves_out_hidden_files() {
        let home = home();
        fs::write(home.path().join("B.txt"), "12").unwrap();
        fs::write(home.path().join("a.txt"), "1").unwrap();

        let files = list(home.path(), "").unwrap();

        let names: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["Documents", "a.txt", "B.txt"]);
        assert!(files[0].folder);
        assert_eq!(files[2].size, 2);
    }

    #[test]
    fn new_names_can_not_leave_the_folder() {
        for name in ["", ".", "..", ".bashrc", "a/b", "../x"] {
            assert!(check_new_name(name).is_err(), "{name:?} was allowed");
        }
        assert!(check_new_name("photo 1.jpg").is_ok());
    }
}
