//! Starts the hub at login, as a systemd user service.

use crate::config::{config_home, data_home, home};
use crate::window::APP_ID;
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const UNIT: &str = "oxideck-hub.service";

fn unit_file(program: &Path) -> String {
    let program = program.display().to_string().replace('%', "%%");
    format!(
        "[Unit]
Description=OxiDeck hub
PartOf=graphical-session.target
After=graphical-session.target

[Service]
ExecStart=\"{program}\"
Restart=on-failure
RestartSec=2

[Install]
WantedBy=graphical-session.target
"
    )
}

fn program_path() -> Result<PathBuf> {
    Ok(home()?.join(".local/bin/oxideck-hub"))
}

/// The program for hooks and agent sessions.
pub fn deck_path() -> Result<PathBuf> {
    Ok(home()?.join(".local/bin/deck"))
}

fn unit_path() -> Result<PathBuf> {
    Ok(config_home()?.join("systemd/user").join(UNIT))
}

/// Makes OxiDeck an app in the desktop's app menu.
fn menu_entry(program: &Path) -> String {
    let program = program.display().to_string().replace('%', "%%");
    format!(
        "[Desktop Entry]
Type=Application
Name=OxiDeck
Comment=Use your laptop, phone and tablet as one
Exec=\"{program}\" window
Icon={APP_ID}
StartupWMClass={APP_ID}
Categories=Utility;
Keywords=phone;tablet;agent;shelf;remote;
"
    )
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

/// Copies this program and `deck` to `~/.local/bin`, adds the app to the menu, then starts it now and at every login.
pub fn install() -> Result<()> {
    let program = program_path()?;
    let unit = unit_path()?;
    let deck = deck_path()?;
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

    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", UNIT])?;
    systemctl(&["restart", UNIT])
}

/// Copy then rename, because a running program can't be overwritten.
fn copy_program(from: &Path, to: &Path) -> Result<()> {
    let new = to.with_extension("new");
    fs::copy(from, &new)
        .and_then(|_| fs::rename(&new, to))
        .with_context(|| format!("could not write {}", to.display()))
}

/// Undoes `install`. The settings file stays.
pub fn uninstall() -> Result<()> {
    let unit = unit_path()?;
    if unit.exists() {
        systemctl(&["disable", "--now", UNIT])?;
        fs::remove_file(&unit)?;
        systemctl(&["daemon-reload"])?;
    }
    let program = program_path()?;
    let files = app_files(&program)?.map(|(path, _)| path);
    for path in files.into_iter().chain([program, deck_path()?]) {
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
