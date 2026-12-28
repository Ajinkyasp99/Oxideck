//! The laptop's monitors, and where each one is on the whole desktop.

use anyhow::Result;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::ConnectionExt as _;

/// A part of the desktop, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// The name of its connector, such as `eDP-1` or `HDMI-1`.
    pub name: String,
    pub area: Area,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub whole: Area,
    /// From left to right.
    pub monitors: Vec<Monitor>,
}

impl Layout {
    pub fn read(display: &str) -> Result<Self> {
        let (x, screen) = x11rb::connect(Some(display))?;
        let root = x.setup().roots[screen].root;
        let size = x.get_geometry(root)?.reply()?;
        let mut monitors: Vec<Monitor> = Vec::new();
        for monitor in x.randr_get_monitors(root, true)?.reply()?.monitors {
            let area = Area {
                x: monitor.x,
                y: monitor.y,
                width: monitor.width,
                height: monitor.height,
            };
            // Mirrored monitors show the same, so one of them is enough.
            if monitors.iter().any(|other| other.area == area) {
                continue;
            }
            let name = x.get_atom_name(monitor.name)?.reply()?.name;
            monitors.push(Monitor {
                name: String::from_utf8_lossy(&name).into_owned(),
                area,
            });
        }
        monitors.sort_by_key(|monitor| (monitor.area.x, monitor.area.y));
        Ok(Self {
            whole: Area {
                x: 0,
                y: 0,
                width: size.width,
                height: size.height,
            },
            monitors,
        })
    }

    /// Where the monitor is, or nothing if it isn't connected any more.
    pub fn find(&self, name: &str) -> Option<Area> {
        let monitor = self.monitors.iter().find(|monitor| monitor.name == name)?;
        Some(monitor.area)
    }
}
