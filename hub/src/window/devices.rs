//! The paired phones and tablets, each as a card.

use super::{Window, icon_button, pairing, section, start, state};
use crate::local::{DeviceInfo, Request, ask};
use crate::phones::word;
use crate::protocol::DeviceKind;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as Column, Button, FlowBox, Label, Orientation, Overlay, SelectionMode, glib,
};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::process::Command;
use std::rc::{Rc, Weak};

pub struct Page {
    pub root: Column,
    cards: FlowBox,
    window: Weak<Window>,
    /// What the cards show now, so they are only rebuilt when something changed.
    shown: RefCell<Option<Vec<DeviceInfo>>>,
}

impl Page {
    pub fn new(window: &Weak<Window>) -> Self {
        let cards = FlowBox::builder()
            .homogeneous(true)
            .min_children_per_line(1)
            .max_children_per_line(3)
            .column_spacing(16)
            .row_spacing(16)
            .selection_mode(SelectionMode::None)
            .build();
        Self {
            root: section("Devices", &[], &cards),
            cards,
            window: window.clone(),
            shown: RefCell::default(),
        }
    }

    pub fn show(&self, devices: Vec<DeviceInfo>) {
        if self.shown.borrow().as_ref() == Some(&devices) {
            return;
        }
        self.cards.remove_all();
        for device in &devices {
            self.cards.append(&self.card(device));
        }
        self.cards.append(&self.pair_card(devices.is_empty()));
        // Only what is inside them can be chosen, not the places around the cards.
        let mut place = self.cards.first_child();
        while let Some(child) = place {
            child.set_focusable(false);
            place = child.next_sibling();
        }
        self.shown.replace(Some(devices));
    }

    fn card(&self, device: &DeviceInfo) -> Overlay {
        let card = card_content(&["oxideck-card"]);
        card.append(&picture(device));
        let name = Label::builder()
            .label(&device.name)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();
        card.append(&name);
        card.append(&if device.connected {
            state("Connected", "connected")
        } else {
            state("Not connected", "away")
        });
        let show = Button::builder()
            .label("Show and control")
            .halign(Align::Center)
            .margin_top(4)
            .css_classes(["pill"])
            .build();
        if device.connected {
            show.add_css_class("suggested-action");
        }
        show.connect_clicked({
            let (window, device) = (self.window.clone(), device.clone());
            move |_| {
                let (Some(window), Ok(program)) = (window.upgrade(), std::env::current_exe())
                else {
                    return;
                };
                start(Command::new(program).args(["show", word(device.kind)]));
                window.say(&format!("Opening {}…", device.name));
            }
        });
        card.append(&show);
        let remove = icon_button("user-trash-symbolic", "Remove this device");
        remove.set_halign(Align::End);
        remove.set_valign(Align::Start);
        remove.set_margin_top(8);
        remove.set_margin_end(8);
        remove.add_css_class("dim-label");
        remove.connect_clicked({
            let (window, device) = (self.window.clone(), device.clone());
            move |_| {
                if let Some(window) = window.upgrade() {
                    ask_to_remove(&window, &device);
                }
            }
        });
        let overlay = Overlay::builder().child(&card).build();
        overlay.add_overlay(&remove);
        overlay
    }

    fn pair_card(&self, first: bool) -> Button {
        let content = card_content(&[]);
        content.set_valign(Align::Center);
        content.append(
            &gtk4::Image::builder()
                .icon_name("list-add-symbolic")
                .pixel_size(32)
                .build(),
        );
        let title = if first {
            "Pair your phone or tablet"
        } else {
            "Pair another device"
        };
        content.append(
            &Label::builder()
                .label(title)
                .css_classes(["heading"])
                .build(),
        );
        let how = Label::builder()
            .label("Scan a code with the OxiDeck app")
            .wrap(true)
            .justify(gtk4::Justification::Center)
            .css_classes(["dim-label"])
            .build();
        content.append(&how);
        let button = Button::builder()
            .child(&content)
            .css_classes(["oxideck-pair"])
            .build();
        let window = self.window.clone();
        button.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                pairing::open(&window);
            }
        });
        button
    }
}

fn card_content(classes: &[&str]) -> Column {
    Column::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .width_request(190)
        .css_classes(classes.to_vec())
        .build()
}

/// An empty screen with the shape of the device, like in the logo.
fn picture(device: &DeviceInfo) -> Column {
    let (width, height) = match device.kind {
        DeviceKind::Phone => (50, 96),
        DeviceKind::Tablet => (132, 92),
    };
    let screen = Column::builder()
        .width_request(width)
        .height_request(height)
        .halign(Align::Center)
        .valign(Align::Center)
        .css_classes(["oxideck-screen"])
        .build();
    if device.connected {
        screen.add_css_class("connected");
    }
    let space = Column::builder().height_request(108).build();
    screen.set_hexpand(true);
    space.append(&screen);
    space
}

fn ask_to_remove(window: &Rc<Window>, device: &DeviceInfo) {
    let dialog = adw::AlertDialog::new(
        Some(&format!("Remove {}?", device.name)),
        Some("It can't use this laptop any more until you pair it again."),
    );
    dialog.add_responses(&[("cancel", "Cancel"), ("remove", "Remove")]);
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    let (window, id) = (window.clone(), device.id.clone());
    glib::spawn_future_local(async move {
        if dialog.choose_future(Some(&window.main)).await == "remove" {
            window.say_if_failed(ask(&Request::RemoveDevice { id }));
            window.refresh();
        }
    });
}
