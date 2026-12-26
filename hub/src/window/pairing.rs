//! The code that a new phone or tablet scans.

use super::Window;
use crate::local::{Answer, Request, ask};
use anyhow::Result;
use gtk4::prelude::*;
use gtk4::{Align, Box as Column, Button, Label, Orientation, gdk, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use qrcode::{Color, QrCode};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// White edge around the QR picture, in squares. Scanners need it.
const QUIET_ZONE: usize = 4;

struct Pairing {
    dialog: adw::Dialog,
    picture: gtk4::Picture,
    message: Label,
    code_ends: Cell<Option<Instant>>,
}

pub fn open(window: &Rc<Window>) {
    // Asked for again, for example from the menu in the top bar.
    if window.main.visible_dialog().is_some() {
        return;
    }
    let new_code = Button::builder()
        .label("New code")
        .halign(Align::Center)
        .build();
    let pairing = Rc::new(Pairing {
        dialog: adw::Dialog::builder()
            .title("Pair a device")
            .content_width(380)
            .build(),
        picture: gtk4::Picture::builder()
            .width_request(300)
            .height_request(300)
            .halign(Align::Center)
            .build(),
        message: Label::builder()
            .wrap(true)
            .justify(gtk4::Justification::Center)
            .build(),
        code_ends: Cell::default(),
    });
    let column = Column::builder()
        .orientation(Orientation::Vertical)
        .spacing(16)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();
    column.append(&pairing.picture);
    column.append(&pairing.message);
    column.append(&new_code);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&column));
    pairing.dialog.set_child(Some(&view));

    new_code.connect_clicked({
        let pairing = Rc::downgrade(&pairing);
        move |_| {
            if let Some(pairing) = pairing.upgrade() {
                pairing.show_new_code();
            }
        }
    });
    pairing.dialog.connect_closed(|_| {
        // The code must not outlive the picture.
        let _ = ask(&Request::CancelPairing);
    });
    pairing.show_new_code();
    pairing.dialog.present(Some(&window.main));

    let window = Rc::downgrade(window);
    glib::timeout_add_local(Duration::from_secs(1), move || {
        let Some(window) = window.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if !pairing.dialog.is_mapped() {
            return glib::ControlFlow::Break;
        }
        if let Some(name) = pairing.new_device() {
            pairing.dialog.close();
            window.say(&format!("{name} is paired"));
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

impl Pairing {
    fn show_new_code(&self) {
        let picture = ask(&Request::NewPairingLink).and_then(|answer| match answer {
            Answer::PairingLink { link, seconds } => {
                self.code_ends
                    .set(Some(Instant::now() + Duration::from_secs(seconds)));
                qr_picture(&link)
            }
            _ => anyhow::bail!("unexpected answer from the hub"),
        });
        match picture {
            Ok(picture) => {
                self.picture.set_paintable(Some(&picture));
                self.message
                    .set_label("Open OxiDeck on the device and scan this code.");
            }
            Err(error) => self.hide_code(&format!("{error:#}")),
        }
    }

    fn hide_code(&self, message: &str) {
        self.code_ends.set(None);
        self.picture.set_paintable(None::<&gdk::Paintable>);
        self.message.set_label(message);
    }

    /// The name of a device that used the code.
    fn new_device(&self) -> Option<String> {
        let Ok(Answer::Devices { devices, pairing }) = ask(&Request::Devices) else {
            return None;
        };
        let ends = self.code_ends.get()?;
        if pairing {
            return None;
        }
        // Before its time is up, a code only stops working by being used.
        if Instant::now() < ends {
            return Some(devices.last()?.name.clone());
        }
        self.hide_code("This code is too old. Make a new one to pair a device.");
        None
    }
}

/// Black squares on white, whatever the desktop theme is.
fn qr_picture(text: &str) -> Result<gdk::MemoryTexture> {
    let code = QrCode::new(text).map_err(|error| anyhow::anyhow!("no QR code: {error}"))?;
    let size = code.width();
    let scale = 8;
    let side = (size + 2 * QUIET_ZONE) * scale;
    let colors = code.to_colors();
    let mut pixels = vec![255u8; side * side * 3];
    for y in 0..side {
        for x in 0..side {
            let (column, row) = (x / scale, y / scale);
            let inside = |n| (QUIET_ZONE..QUIET_ZONE + size).contains(&n);
            if inside(column)
                && inside(row)
                && colors[(row - QUIET_ZONE) * size + column - QUIET_ZONE] == Color::Dark
            {
                let start = (y * side + x) * 3;
                pixels[start..start + 3].fill(0);
            }
        }
    }
    Ok(gdk::MemoryTexture::new(
        side as i32,
        side as i32,
        gdk::MemoryFormat::R8g8b8,
        &glib::Bytes::from_owned(pixels),
        side * 3,
    ))
}
