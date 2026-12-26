//! The shared shelf: the last few texts, pictures and files, as plain files in one folder.
//!
//! A file name is `<time in ms>~<device>~<name>`, so the folder itself is the whole list.

use crate::files;
use crate::hub::Hub;
use crate::protocol::HubMessage;
use crate::server::{Socket, send};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_ITEMS: usize = 50;
pub const MAX_ITEM_BYTES: u64 = 100 * 1024 * 1024;
const MAX_PREVIEW: usize = 2_000;
const TEXT_NAME: &str = "text.txt";

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Text,
    Image,
    File,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Also its file name on the shelf.
    pub id: String,
    pub kind: ItemKind,
    pub name: String,
    /// The device it came from.
    pub from: String,
    pub size: u64,
    /// Seconds since 1970.
    pub time: u64,
    /// The start of a text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

pub struct Shelf {
    pub folder: PathBuf,
}

impl Shelf {
    /// Newest first.
    pub fn list(&self) -> Vec<Item> {
        let Ok(files) = fs::read_dir(&self.folder) else {
            return Vec::new(); // nothing was added yet
        };
        let mut items: Vec<_> = files
            .flatten()
            .filter_map(|file| self.item(&file.file_name().into_string().ok()?))
            .collect();
        items.sort_by(|a, b| b.id.cmp(&a.id));
        items
    }

    fn item(&self, id: &str) -> Option<Item> {
        let mut parts = id.splitn(3, '~');
        let (time, from, name) = (parts.next()?, parts.next()?, parts.next()?);
        let path = self.folder.join(id);
        let size = fs::metadata(&path).ok()?.len();
        let kind = kind_of(name);
        let text = (kind == ItemKind::Text).then(|| {
            let bytes = fs::read(&path).unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            text.chars().take(MAX_PREVIEW).collect()
        });
        Some(Item {
            id: id.into(),
            kind,
            name: name.into(),
            from: from.into(),
            size,
            time: time.parse::<u64>().ok()? / 1000,
            text,
        })
    }

    /// A path for an item, only if it really is on the shelf.
    pub fn path(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            self.list().iter().any(|item| item.id == id),
            "this is no longer on the shelf"
        );
        Ok(self.folder.join(id))
    }

    /// False if the newest item already has this text.
    pub fn add_text(&self, from: &str, text: &str) -> Result<bool> {
        self.add(from, TEXT_NAME, text.as_bytes())
    }

    /// False if the same thing is already on the shelf.
    pub fn add(&self, from: &str, name: &str, content: &[u8]) -> Result<bool> {
        ensure!(content.len() as u64 <= MAX_ITEM_BYTES, "this is too large");
        if content.is_empty() || self.has(content) {
            return Ok(false);
        }
        let mut part = self.new_part()?;
        part.write_all(content)?;
        self.finish(part, from, name)?;
        Ok(true)
    }

    /// A temporary file for something that arrives in pieces.
    pub fn new_part(&self) -> Result<tempfile::NamedTempFile> {
        fs::create_dir_all(&self.folder)?;
        tempfile::Builder::new()
            .prefix(".part-")
            .tempfile_in(&self.folder)
            .context("the shelf can't be written to")
    }

    /// Puts a finished temporary file on the shelf and returns its id.
    pub fn finish(&self, part: tempfile::NamedTempFile, from: &str, name: &str) -> Result<String> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
        // Always later than the newest, so the order stays right when things arrive together.
        let newest = self.list().first().and_then(|item| time_of(&item.id));
        let time = newest.map_or(now, |newest| now.max(newest + 1));
        let id = format!("{time}~{}~{}", tidy(from), tidy(name));
        part.persist_noclobber(self.folder.join(&id))?;
        for old in self.list().split_off(MAX_ITEMS.min(self.list().len())) {
            fs::remove_file(self.folder.join(old.id))?;
        }
        Ok(id)
    }

    fn has(&self, content: &[u8]) -> bool {
        self.list().iter().any(|item| {
            item.size == content.len() as u64
                && fs::read(self.folder.join(&item.id)).is_ok_and(|other| other == content)
        })
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        fs::remove_file(self.path(id)?).context("this can't be deleted")
    }

    pub fn clear(&self) -> Result<()> {
        for item in self.list() {
            fs::remove_file(self.folder.join(item.id))?;
        }
        Ok(())
    }
}

pub async fn download(mut socket: Socket, hub: &Hub, id: &str) -> Result<()> {
    let sent = match hub.shelf.path(id) {
        Ok(path) => {
            let name = id.splitn(3, '~').last().unwrap_or(id).to_owned();
            files::send_content(&mut socket, &path, name).await
        }
        Err(error) => Err(error),
    };
    if let Err(error) = sent {
        files::report(&mut socket, &error).await?;
    }
    socket.close(None).await?;
    Ok(())
}

pub async fn upload(
    mut socket: Socket,
    hub: &Hub,
    from: &str,
    name: &str,
    size: u64,
) -> Result<()> {
    if let Err(error) = receive(&mut socket, hub, from, name, size).await {
        files::report(&mut socket, &error).await?;
    }
    socket.close(None).await?;
    Ok(())
}

async fn receive(socket: &mut Socket, hub: &Hub, from: &str, name: &str, size: u64) -> Result<()> {
    ensure!(size <= MAX_ITEM_BYTES, "this is too large for the shelf");
    let part = hub.shelf.new_part()?;
    let sha256 = files::receive_content(socket, part.reopen()?, size).await?;
    let id = hub.shelf.finish(part, from, name)?;
    hub.shelf_changed();
    send(socket, &HubMessage::ShelfAdded { id, sha256 }).await?;
    Ok(())
}

fn time_of(id: &str) -> Option<u64> {
    id.split('~').next()?.parse().ok()
}

fn kind_of(name: &str) -> ItemKind {
    let extension = Path::new(name).extension().and_then(|e| e.to_str());
    if name == TEXT_NAME {
        return ItemKind::Text;
    }
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("png" | "jpg" | "jpeg" | "webp" | "gif") => ItemKind::Image,
        _ => ItemKind::File,
    }
}

/// Keeps a name usable as part of a file name.
fn tidy(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/~\\".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(80)
        .collect();
    if name.is_empty() {
        "unnamed".into()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf() -> (tempfile::TempDir, Shelf) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("shelf");
        (dir, Shelf { folder })
    }

    #[test]
    fn keeps_the_newest_first_with_kind_and_sender() {
        let (_dir, shelf) = shelf();
        shelf.add_text("Laptop", "hello").unwrap();
        shelf.add("Pixel", "shot.PNG", b"png").unwrap();
        shelf.add("Pixel", "a/b~c.pdf", b"pdf").unwrap();

        let items = shelf.list();

        let about: Vec<_> = items
            .iter()
            .map(|i| (i.kind, i.name.as_str(), i.from.as_str()))
            .collect();
        assert_eq!(
            about,
            [
                (ItemKind::File, "a_b_c.pdf", "Pixel"),
                (ItemKind::Image, "shot.PNG", "Pixel"),
                (ItemKind::Text, "text.txt", "Laptop"),
            ]
        );
        assert_eq!(items[2].text.as_deref(), Some("hello"));
    }

    #[test]
    fn the_same_thing_is_not_added_twice() {
        let (_dir, shelf) = shelf();

        assert!(shelf.add_text("Laptop", "hello").unwrap());
        assert!(!shelf.add_text("Pixel", "hello").unwrap());
        assert!(!shelf.add_text("Laptop", "").unwrap());

        assert_eq!(shelf.list().len(), 1);
    }

    #[test]
    fn only_the_last_fifty_stay() {
        let (_dir, shelf) = shelf();
        for n in 0..MAX_ITEMS + 3 {
            shelf.add_text("Laptop", &format!("text {n}")).unwrap();
        }

        let items = shelf.list();

        assert_eq!(items.len(), MAX_ITEMS);
        assert_eq!(items[0].text.as_deref(), Some("text 52"));
        assert_eq!(items[49].text.as_deref(), Some("text 3"));
    }

    #[test]
    fn deletes_one_or_all_but_nothing_outside_the_shelf() {
        let (dir, shelf) = shelf();
        let outside = dir.path().join("keep.txt");
        fs::write(&outside, "keep").unwrap();
        shelf.add_text("Laptop", "one").unwrap();
        shelf.add_text("Laptop", "two").unwrap();

        assert!(shelf.delete("../keep.txt").is_err());
        shelf.delete(&shelf.list()[0].id).unwrap();
        assert_eq!(shelf.list().len(), 1);
        shelf.clear().unwrap();

        assert!(shelf.list().is_empty());
        assert!(outside.exists());
    }
}
