//! The small sign at the top of the laptop screen when a device starts to watch. Runs as its own
//! program and closes itself. After that, the icon in the top bar still shows it.

use crate::local::{Answer, Request, ask};
use anyhow::{Context, Result};
use gdk4_x11::X11Surface;
use gtk4::prelude::*;
use gtk4::{Application, ApplicationWindow, Box as Row, Button, Label, Orientation, glib};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt as _};
use x11rb::wrapper::ConnectionExt as _;

const CHECK_EVERY: Duration = Duration::from_millis(500);
const SHOWN_FOR: Duration = Duration::from_secs(4);

pub fn run() -> glib::ExitCode {
    let app = Application::builder()
        .application_id("dev.oxideck.Sign")
        .build();
    app.connect_activate(|app| {
        if app.active_window().is_none() {
            build(app);
        }
    });
    app.run_with_args::<&str>(&[])
}

/// Nothing if nobody is watching, or if the hub is gone.
fn text() -> Option<String> {
    let Ok(Answer::Viewers { mut names }) = ask(&Request::Viewers) else {
        return None;
    };
    names.sort();
    names.dedup();
    let verb = if names.len() == 1 { "is" } else { "are" };
    (!names.is_empty()).then(|| format!("{} {verb} using this laptop", names.join(" and ")))
}

fn build(app: &Application) {
    let Some(first) = text() else { return };
    let label = Label::new(Some(&first));
    // Mouse only. Otherwise text typed on the device could press it.
    let disconnect = Button::builder()
        .label("Disconnect")
        .focusable(false)
        .build();
    disconnect.connect_clicked(|_| {
        let _ = ask(&Request::DisconnectViewers);
    });
    let row = Row::builder()
        .orientation(Orientation::Horizontal)
        .spacing(12)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(14)
        .margin_end(6)
        .build();
    row.append(&label);
    row.append(&disconnect);
    let window = ApplicationWindow::builder()
        .application(app)
        .title("OxiDeck: device connected")
        .decorated(false)
        .resizable(false)
        .focusable(false)
        .child(&row)
        .build();

    window.connect_realize(|window| {
        // Without this it is an ordinary window, which still shows but can be covered.
        if let Err(error) = keep_on_top(window) {
            eprintln!("the sign may be covered by other windows: {error:#}");
        }
    });
    // Not present(), which would ask for the keyboard.
    window.set_visible(true);
    let started = Instant::now();
    glib::timeout_add_local(CHECK_EVERY, {
        let app = app.clone();
        move || match text() {
            Some(text) if started.elapsed() < SHOWN_FOR => {
                label.set_label(&text);
                glib::ControlFlow::Continue
            }
            _ => {
                app.quit();
                glib::ControlFlow::Break
            }
        }
    });
}

/// Makes the window a pop-up that the desktop doesn't manage, at the top middle. That keeps it above
/// other windows and on every workspace, and it never takes the keyboard away from the program in
/// use, which would also swallow text typed on the device. GTK 4 has no call for this.
fn keep_on_top(window: &ApplicationWindow) -> Result<()> {
    let surface = window.surface().context("no surface")?;
    let id = surface
        .downcast::<X11Surface>()
        .map_err(|_| anyhow::anyhow!("not an X11 window"))?
        .xid() as u32;
    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    let unmanaged = ChangeWindowAttributesAux::new().override_redirect(1);
    x.change_window_attributes(id, &unmanaged)?;
    let (_, width, _, _) = window.measure(Orientation::Horizontal, -1);
    let screen_width = i32::from(x.get_geometry(root)?.reply()?.width);
    let place = ConfigureWindowAux::new()
        .x((screen_width - width) / 2)
        .y(36);
    x.configure_window(id, &place)?;
    // Waits until the server has done it, because the window is shown right after this.
    x.sync()?;
    Ok(())
}
