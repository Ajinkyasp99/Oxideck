//! Starts the hub at login, as a systemd user service.

use crate::config::{config_home, data_home, home};
use crate::hooks;
use crate::window::APP_ID;
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const UNIT: &str = "oxideck-hub.service";

/// The Debian package puts the programs here, and brings its own service, menu entry and icons.
const PACKAGE_FOLDER: &str = "/usr/bin";

fn unit_file(program: &Path) -> String {
    for_program(include_str!("../assets/oxideck-hub.service"), program)
}

/// `scripts/build-deb.sh` fills in the same files for the package.
fn for_program(template: &str, program: &Path) -> String {
    let program = program.display().to_string().replace('%', "%%");
    template.replace("@PROGRAM@", &program)
}

fn is_packaged(program: &Path) -> bool {
    program.parent() == Some(Path::new(PACKAGE_FOLDER))
}

fn from_package() -> Result<bool> {
    Ok(is_packaged(&std::env::current_exe()?))
}

fn program_path() -> Result<PathBuf> {
    Ok(home()?.join(".local/bin/oxideck-hub"))
}

/// The program for hooks and agent sessions.
pub fn deck_path() -> Result<PathBuf> {
    if from_package()? {
        Ok(Path::new(PACKAGE_FOLDER).join("deck"))
    } else {
        copied_deck_path()
    }
}

fn copied_deck_path() -> Result<PathBuf> {
    Ok(home()?.join(".local/bin/deck"))
}

fn unit_path() -> Result<PathBuf> {
    Ok(config_home()?.join("systemd/user").join(UNIT))
}

/// Makes OxiDeck an app in the desktop's app menu.
fn menu_entry(program: &Path) -> String {
    for_program(include_str!("../assets/dev.oxideck.Hub.desktop"), program)
}

/// The files that make OxiDeck an app, with their content.
fn app_files(program: &Path) -> Result<[(PathBuf, String); 3]> {
    let data = data_home()?;
    let icons = data.join("icons/hicolor");
    Ok([
        (
            data.join(format!("applications/{APP_ID}.desktop")),
            menu_entry(program),
        ),
        (
            icons.join(format!("scalable/apps/{APP_ID}.svg")),
            include_str!("../assets/dev.oxideck.Hub.svg").into(),
        ),
        (
            icons.join(format!("symbolic/apps/{APP_ID}-symbolic.svg")),
            include_str!("../assets/dev.oxideck.Hub-symbolic.svg").into(),
        ),
    ])
}

/// Starts the hub now and at every login. Without the package, it first copies this program and
/// `deck` to `~/.local/bin` and adds the app to the menu.
pub fn install() -> Result<()> {
    if from_package()? {
        // An earlier copy in the home folder would be used instead of the package.
        hooks::update(&deck_path()?)?;
        remove_copies()?;
    } else {
        copy_to_home()?;
    }
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", UNIT])?;
    systemctl(&["restart", UNIT])
}

fn copy_to_home() -> Result<()> {
    let program = program_path()?;
    let unit = unit_path()?;
    let deck = copied_deck_path()?;
    fs::create_dir_all(program.parent().expect("the path has a folder"))?;
    let this = std::env::current_exe()?;
    copy_program(&this.with_file_name("deck"), &deck)?;
    copy_program(&this, &program)?;
    for (path, content) in app_files(&program)?
        .into_iter()
        .chain([(unit, unit_file(&program))])
    {
        fs::create_dir_all(path.parent().expect("every path has a folder"))?;
        fs::write(&path, content).with_context(|| format!("could not write {}", path.display()))?;
    }
    Ok(())
}

/// Copy then rename, because a running program can't be overwritten.
fn copy_program(from: &Path, to: &Path) -> Result<()> {
    let new = to.with_extension("new");
    fs::copy(from, &new)
        .and_then(|_| fs::rename(&new, to))
        .with_context(|| format!("could not write {}", to.display()))
}

/// Undoes `install`. The settings file stays, and so does the package.
pub fn uninstall() -> Result<()> {
    remove_copies()?;
    if from_package()? {
        systemctl(&["disable", "--now", UNIT])?;
    }
    Ok(())
}

fn remove_copies() -> Result<()> {
    let unit = unit_path()?;
    if unit.exists() {
        systemctl(&["disable", "--now", UNIT])?;
        fs::remove_file(&unit)?;
        systemctl(&["daemon-reload"])?;
    }
    let program = program_path()?;
    let files = app_files(&program)?.map(|(path, _)| path);
    for path in files.into_iter().chain([program, copied_deck_path()?]) {
        if path.exists() {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn systemctl(args: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()?;
    if !status.success() {
        bail!("systemctl --user {} failed", args.join(" "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_programs_in_the_system_folder_come_from_the_package() {
        assert!(is_packaged(Path::new("/usr/bin/oxideck-hub")));
        assert!(!is_packaged(Path::new("/home/me/.local/bin/oxideck-hub")));
        assert!(!is_packaged(Path::new(
            "/src/hub/target/release/oxideck-hub"
        )));
    }

    #[test]
    fn starts_at_login_and_restarts_only_after_a_crash() {
        let unit = unit_file(Path::new("/home/me/.local/bin/oxideck-hub"));

        for line in [
            r#"ExecStart="/home/me/.local/bin/oxideck-hub""#,
            "WantedBy=graphical-session.target",
            "PartOf=graphical-session.target",
            "Restart=on-failure",
        ] {
            assert!(
                unit.lines().any(|l| l == line),
                "missing {line} in:\n{unit}"
            );
        }
    }

    #[test]
    fn the_app_menu_entry_opens_the_window() {
        let entry = menu_entry(Path::new("/home/a b/50%/hub"));

        for line in [
            "Name=OxiDeck",
            r#"Exec="/home/a b/50%%/hub" window"#,
            "Icon=dev.oxideck.Hub",
            "StartupWMClass=dev.oxideck.Hub",
        ] {
            assert!(entry.lines().any(|l| l == line), "missing {line}:\n{entry}");
        }
    }

    #[test]
    fn escapes_characters_systemd_would_expand() {
        let unit = unit_file(Path::new("/home/a b/100%/hub"));

        assert!(
            unit.contains(r#"ExecStart="/home/a b/100%%/hub""#),
            "{unit}"
        );
    }
}
