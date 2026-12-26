//! The hub's one settings file, `~/.config/oxideck/hub.json`.

use crate::identity::Identity;
use crate::protocol::DeviceKind;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub const DEFAULT_PORT: u16 = 47810;

/// Everything the hub remembers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    /// Created on the first run.
    pub identity: Option<Identity>,
    #[serde(default)]
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub public_key: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            identity: None,
            devices: Vec::new(),
        }
    }
}

impl Config {
    /// A broken file is an error, never replaced, because it holds the paired devices.
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("{} is not a valid settings file", path.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("could not read {}", path.display())),
        }
    }

    /// Writes a new file and swaps it in, so a crash can't leave half a file behind.
    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomically(path, &format!("{}\n", serde_json::to_string_pretty(self)?))
    }
}

/// Replaces a file in one step, so it is never half written. A new file is private to the user.
pub fn write_atomically(path: &Path, content: &str) -> Result<()> {
    let write = || -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let new = path.with_extension("json.new");
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&new)?;
        if let Ok(old) = fs::metadata(path) {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, path)?;
        Ok(())
    };
    write().with_context(|| format!("could not write {}", path.display()))
}

/// `~/.config`, or wherever the desktop says it is.
pub fn config_home() -> Result<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if Path::new(&dir).is_absolute() => Ok(dir.into()),
        _ => Ok(home()?.join(".config")),
    }
}

/// `~/.local/share/oxideck/shelf`, or wherever the desktop keeps such things.
pub fn default_shelf() -> Result<PathBuf> {
    Ok(data_home()?.join("oxideck/shelf"))
}

pub fn data_home() -> Result<PathBuf> {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(dir) if Path::new(&dir).is_absolute() => Ok(dir.into()),
        _ => Ok(home()?.join(".local/share")),
    }
}

pub fn home() -> Result<PathBuf> {
    std::env::home_dir().context("no home folder")
}

pub fn default_path() -> Result<PathBuf> {
    Ok(config_home()?.join("oxideck/hub.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_missing_file_means_default_settings() {
        let dir = tempfile::tempdir().unwrap();

        let config = Config::load(&dir.path().join("hub.json")).unwrap();

        assert_eq!(config, Config::default());
        assert_eq!(config.port, 47810);
    }

    #[test]
    fn saved_settings_come_back_from_a_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("oxideck/hub.json");
        let config = Config {
            port: 5000,
            identity: Some(Identity::generate().unwrap()),
            devices: vec![Device {
                id: "a1".into(),
                name: "Pixel".into(),
                kind: DeviceKind::Phone,
                public_key: "key".into(),
            }],
        };

        config.save(&path).unwrap();

        assert_eq!(Config::load(&path).unwrap(), config);
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn uses_the_port_from_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.json");
        fs::write(&path, r#"{"port": 5000}"#).unwrap();

        assert_eq!(Config::load(&path).unwrap().port, 5000);
    }

    #[test]
    fn a_broken_file_is_reported_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.json");
        fs::write(&path, "{oops").unwrap();

        let error = format!("{:#}", Config::load(&path).unwrap_err());

        assert!(error.contains("hub.json"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "{oops");
    }

    #[test]
    fn a_misspelt_setting_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.json");
        fs::write(&path, r#"{"port": 5000, "prot": 1}"#).unwrap();

        let error = format!("{:#}", Config::load(&path).unwrap_err());

        assert!(error.contains("prot"), "{error}");
    }
}
