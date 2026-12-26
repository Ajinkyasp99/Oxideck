//! Reads the laptop's current state.

use crate::protocol::{Battery, Status};
use std::fs;
use std::path::Path;

pub fn current() -> Status {
    Status {
        name: read(Path::new("/proc/sys/kernel/hostname")).unwrap_or_else(|| "laptop".into()),
        hub_version: env!("CARGO_PKG_VERSION").into(),
        battery: read_battery(Path::new("/sys/class/power_supply")),
    }
}

fn read(path: &Path) -> Option<String> {
    Some(fs::read_to_string(path).ok()?.trim().to_owned())
}

fn read_battery(power_supplies: &Path) -> Option<Battery> {
    fs::read_dir(power_supplies)
        .ok()?
        .flatten()
        .find_map(|entry| {
            let field = |name| read(&entry.path().join(name));
            // "Device" marks the battery of an accessory, such as a mouse.
            if field("type")? != "Battery" || field("scope").as_deref() == Some("Device") {
                return None;
            }
            Some(Battery {
                percent: field("capacity")?.parse().ok()?,
                charging: field("status")? == "Charging",
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supply(root: &Path, name: &str, files: &[(&str, &str)]) {
        let dir = root.join(name);
        fs::create_dir(&dir).unwrap();
        for (file, text) in files {
            fs::write(dir.join(file), format!("{text}\n")).unwrap();
        }
    }

    #[test]
    fn reads_the_laptop_battery() {
        let root = tempfile::tempdir().unwrap();
        supply(root.path(), "AC", &[("type", "Mains"), ("online", "1")]);
        supply(
            root.path(),
            "BAT0",
            &[
                ("type", "Battery"),
                ("capacity", "73"),
                ("status", "Charging"),
            ],
        );

        assert_eq!(
            read_battery(root.path()),
            Some(Battery {
                percent: 73,
                charging: true
            })
        );
    }

    #[test]
    fn a_discharging_battery_is_not_charging() {
        let root = tempfile::tempdir().unwrap();
        supply(
            root.path(),
            "BAT0",
            &[
                ("type", "Battery"),
                ("capacity", "40"),
                ("status", "Discharging"),
            ],
        );

        assert_eq!(
            read_battery(root.path()),
            Some(Battery {
                percent: 40,
                charging: false
            })
        );
    }

    #[test]
    fn ignores_the_battery_of_a_wireless_mouse() {
        let root = tempfile::tempdir().unwrap();
        supply(
            root.path(),
            "hidpp_battery_0",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("capacity", "10"),
                ("status", "Discharging"),
            ],
        );

        assert_eq!(read_battery(root.path()), None);
    }

    #[test]
    fn current_status_names_this_computer_and_version() {
        let status = current();

        let hostname = fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
        assert_eq!(status.name, hostname.trim());
        assert_eq!(status.hub_version, env!("CARGO_PKG_VERSION"));
    }
}
