//! The small bar beside the picture of a phone or tablet, with volume, lock, unlock, Back, Home and
//! Recent apps. The picture is scrcpy's own window, so the bar is a second window that stays
//! attached to it.

use anyhow::{Context, Result};
use gdk4_x11::X11Surface;
use gtk4::prelude::*;
use gtk4::{Application, ApplicationWindow, Box as Column, Button, DrawingArea, Image};
use gtk4::{Orientation, Separator, Widget};
use gtk4::{cairo, gdk};
use std::f64::consts::PI;
use std::thread;
use tokio::sync::mpsc::UnboundedSender;
use x11rb::connection::Connection;
use x11rb::properties::WmHints;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux,
    ConnectionExt as _, EventMask, PropMode, Window,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Between the bar and the window it belongs to.
const GAP: i32 = 6;
const BUTTON: i32 = 44;
const STYLE: &str = "
    window.oxideck-buttons { background: #17191d; border-radius: 0; }
    window.oxideck-buttons button {
        background: transparent; border: none; box-shadow: none; padding: 0; color: #f1ede9;
    }
    window.oxideck-buttons separator { background: #2e333a; margin: 4px 8px; min-height: 1px; }
    window.oxideck-buttons button:hover { background: #2e333a; }
    window.oxideck-buttons button:active { background: #f08a4b; color: #2b1405; }
";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    VolumeUp,
    VolumeDown,
    Lock,
    Unlock,
    Back,
    Home,
    Recent,
}

impl Key {
    fn name(self) -> &'static str {
        match self {
            Self::VolumeUp => "Volume up",
            Self::VolumeDown => "Volume down",
            Self::Lock => "Lock",
            Self::Unlock => "Wake up and unlock. Type your PIN on the keyboard, then press Enter.",
            Self::Back => "Back",
            Self::Home => "Home",
            Self::Recent => "Recent apps",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Area {
    fn right(self) -> i32 {
        self.x + self.width
    }

    fn overlap(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        Self {
            x,
            y,
            width: (self.right().min(other.right()) - x).max(0),
            height: ((self.y + self.height).min(other.y + other.height) - y).max(0),
        }
    }

    fn contains(self, x: i32, y: i32) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

/// Where the bar goes: right of the window, or left of it, or inside its right edge if the window
/// fills the screen.
fn place(window: Area, screen: Area, (width, height): (i32, i32)) -> (i32, i32) {
    let right = window.right() + GAP;
    let left = window.x - GAP - width;
    let x = if right + width <= screen.right() {
        right
    } else if left >= screen.x {
        left
    } else {
        window.right().min(screen.right()) - GAP - width
    };
    let lowest = screen.y + screen.height - height;
    let middle = window.y + (window.height - height) / 2;
    (x, middle.min(lowest).max(screen.y))
}

/// Opens the bar for another program's window. It sends what is pressed to `keys`.
pub fn open(app: &Application, owner: Window, keys: &UnboundedSender<Key>) -> ApplicationWindow {
    let column = Column::new(Orientation::Vertical, 0);
    for key in [
        Key::VolumeUp,
        Key::VolumeDown,
        Key::Lock,
        Key::Unlock,
        Key::Back,
        Key::Home,
        Key::Recent,
    ] {
        let button = Button::builder()
            .child(&picture(key))
            .tooltip_text(key.name())
            .focusable(false)
            .build();
        button.connect_clicked({
            let keys = keys.clone();
            move |_| {
                let _ = keys.send(key);
            }
        });
        if matches!(key, Key::Lock | Key::Back) {
            column.append(&Separator::new(Orientation::Horizontal));
        }
        column.append(&button);
    }
    let window = ApplicationWindow::builder()
        .application(app)
        .title("OxiDeck buttons")
        .decorated(false)
        .resizable(false)
        .focusable(false)
        .child(&column)
        .build();
    window.add_css_class("oxideck-buttons");
    let style = gtk4::CssProvider::new();
    style.load_from_string(STYLE);
    gtk4::style_context_add_provider_for_display(
        &gtk4::prelude::WidgetExt::display(&window),
        &style,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    window.connect_realize(move |window| {
        if let Err(error) = attach(window, owner) {
            eprintln!("the buttons can't follow the window: {error:#}");
        }
    });
    // Not present(), which would ask for the keyboard.
    window.set_visible(true);
    window
}

fn picture(key: Key) -> Widget {
    let icon = match key {
        Key::VolumeUp => "audio-volume-high-symbolic",
        Key::VolumeDown => "audio-volume-low-symbolic",
        Key::Lock => "changes-prevent-symbolic",
        Key::Unlock => "changes-allow-symbolic",
        Key::Back | Key::Home | Key::Recent => {
            let area = DrawingArea::builder()
                .content_width(BUTTON)
                .content_height(BUTTON)
                .build();
            area.set_draw_func(move |area, cairo, _, _| draw(key, &area.color(), cairo));
            return area.upcast();
        }
    };
    let image = Image::builder()
        .icon_name(icon)
        .pixel_size(18)
        .width_request(BUTTON)
        .height_request(BUTTON)
        .build();
    image.upcast()
}

/// The three signs that Android itself uses. The others have icons.
fn draw(key: Key, color: &gdk::RGBA, cairo: &cairo::Context) {
    let middle = f64::from(BUTTON) / 2.0;
    cairo.set_source_rgba(
        color.red().into(),
        color.green().into(),
        color.blue().into(),
        color.alpha().into(),
    );
    cairo.set_line_width(2.0);
    cairo.set_line_join(cairo::LineJoin::Round);
    match key {
        Key::Back => {
            cairo.move_to(middle + 5.0, middle - 7.5);
            cairo.line_to(middle - 7.5, middle);
            cairo.line_to(middle + 5.0, middle + 7.5);
            cairo.close_path();
        }
        Key::Home => cairo.arc(middle, middle, 7.5, 0.0, 2.0 * PI),
        Key::Recent => cairo.rectangle(middle - 6.5, middle - 6.5, 13.0, 13.0),
        Key::VolumeUp | Key::VolumeDown | Key::Lock | Key::Unlock => {}
    }
    // Fails only if the window is gone already.
    let _ = cairo.stroke();
}

/// Tells the desktop that the bar belongs to `owner`, so both are covered, hidden and moved to
/// another workspace together. Then follows the owner until it closes.
fn attach(window: &ApplicationWindow, owner: Window) -> Result<()> {
    let surface = window
        .surface()
        .context("no surface")?
        .downcast::<X11Surface>()
        .map_err(|_| anyhow::anyhow!("not an X11 window"))?;
    surface.set_skip_taskbar_hint(true);
    surface.set_skip_pager_hint(true);
    // Says that nobody asked for this window, so it doesn't get the keyboard when it appears.
    surface.set_user_time(0);
    let bar = surface.xid() as Window;
    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    x.change_property32(
        PropMode::REPLACE,
        bar,
        AtomEnum::WM_TRANSIENT_FOR,
        AtomEnum::WINDOW,
        &[owner],
    )?;
    never_take_keyboard(&x, bar)?;
    let size = |orientation| window.measure(orientation, -1).1 * window.scale_factor();
    let size = (size(Orientation::Horizontal), size(Orientation::Vertical));

    let follow_owner = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
    x.change_window_attributes(owner, &follow_owner)?.check()?;
    // The desktop chooses a place for every new window, so it is put right after it appears too.
    x.change_window_attributes(bar, &follow_owner)?.check()?;
    move_beside(&x, root, bar, owner, size)?;
    thread::spawn(move || {
        while let Ok(event) = x.wait_for_event() {
            match event {
                Event::DestroyNotify(gone) if [bar, owner].contains(&gone.window) => return,
                Event::ConfigureNotify(moved) if moved.window == owner => {}
                // GTK wrote its own hints just before.
                Event::MapNotify(shown) if shown.window == bar => {
                    let _ = never_take_keyboard(&x, bar);
                }
                _ => continue,
            }
            if move_beside(&x, root, bar, owner, size).is_err() {
                return;
            }
        }
    });
    Ok(())
}

/// A click on the bar must not stop the owner from getting what is typed.
fn never_take_keyboard(x: &RustConnection, bar: Window) -> Result<()> {
    let mut hints = WmHints::get(x, bar)?.reply()?.unwrap_or_default();
    hints.input = Some(false);
    hints.set(x, bar)?;
    let protocols = atom(x, "WM_PROTOCOLS")?;
    let take_focus = atom(x, "WM_TAKE_FOCUS")?;
    let answer = x
        .get_property(false, bar, protocols, AtomEnum::ATOM, 0, 32)?
        .reply()?;
    let kept: Vec<u32> = answer
        .value32()
        .into_iter()
        .flatten()
        .filter(|&protocol| protocol != take_focus)
        .collect();
    x.change_property32(PropMode::REPLACE, bar, protocols, AtomEnum::ATOM, &kept)?;
    x.sync()?;
    Ok(())
}

fn move_beside(
    x: &RustConnection,
    root: Window,
    bar: Window,
    owner: Window,
    size: (i32, i32),
) -> Result<()> {
    let inside = x.get_geometry(owner)?.reply()?;
    let corner = x.translate_coordinates(owner, root, 0, 0)?.reply()?;
    // Left, right, top and bottom of the frame that the desktop draws around the window.
    let frame = numbers(x, owner, "_NET_FRAME_EXTENTS")?;
    let edge = |n: usize| frame.get(n).map_or(0, |&edge| edge as i32);
    let window = Area {
        x: i32::from(corner.dst_x) - edge(0),
        y: i32::from(corner.dst_y) - edge(2),
        width: i32::from(inside.width) + edge(0) + edge(1),
        height: i32::from(inside.height) + edge(2) + edge(3),
    };
    let (to_x, to_y) = place(window, usable_screen(x, root, window)?, size);
    x.configure_window(bar, &ConfigureWindowAux::new().x(to_x).y(to_y))?;
    x.flush()?;
    Ok(())
}

/// The monitor that shows the window, without the desktop's own bars.
fn usable_screen(x: &RustConnection, root: Window, window: Area) -> Result<Area> {
    let whole = x.get_geometry(root)?.reply()?;
    let whole = Area {
        x: 0,
        y: 0,
        width: whole.width.into(),
        height: whole.height.into(),
    };
    let middle = (window.x + window.width / 2, window.y + window.height / 2);
    let monitor = x
        .randr_get_monitors(root, true)?
        .reply()?
        .monitors
        .into_iter()
        .map(|monitor| Area {
            x: monitor.x.into(),
            y: monitor.y.into(),
            width: monitor.width.into(),
            height: monitor.height.into(),
        })
        .find(|monitor| monitor.contains(middle.0, middle.1))
        .unwrap_or(whole);
    let usable = match numbers(x, root, "_NET_WORKAREA")?[..] {
        [x, y, width, height, ..] => Area {
            x: x as i32,
            y: y as i32,
            width: width as i32,
            height: height as i32,
        },
        _ => whole,
    };
    Ok(monitor.overlap(usable))
}

fn atom(x: &RustConnection, name: &str) -> Result<u32> {
    Ok(x.intern_atom(false, name.as_bytes())?.reply()?.atom)
}

/// A property that is a list of numbers. Empty if it isn't set.
fn numbers(x: &RustConnection, window: Window, name: &str) -> Result<Vec<u32>> {
    let answer = x
        .get_property(false, window, atom(x, name)?, AtomEnum::ANY, 0, 1024)?
        .reply()?;
    Ok(answer.value32().into_iter().flatten().collect())
}

/// All windows with this title.
pub fn windows_named(title: &str) -> Result<Vec<Window>> {
    let (x, screen) = x11rb::connect(None)?;
    let name = atom(&x, "_NET_WM_NAME")?;
    let mut found = Vec::new();
    for window in numbers(&x, x.setup().roots[screen].root, "_NET_CLIENT_LIST")? {
        let answer = x
            .get_property(false, window, name, AtomEnum::ANY, 0, 1024)?
            .reply();
        // It may have closed since.
        if answer.is_ok_and(|answer| answer.value == title.as_bytes()) {
            found.push(window);
        }
    }
    Ok(found)
}

/// Brings another program's window to the front.
pub fn bring_to_front(window: Window) -> Result<()> {
    let (x, screen) = x11rb::connect(None)?;
    // 2 says that the user asked for it.
    let message =
        ClientMessageEvent::new(32, window, atom(&x, "_NET_ACTIVE_WINDOW")?, [2, 0, 0, 0, 0]);
    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
    x.send_event(false, x.setup().roots[screen].root, mask, message)?;
    x.sync()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area {
        x: 0,
        y: 32,
        width: 1920,
        height: 1048,
    };
    const BAR: (i32, i32) = (44, 132);

    fn window(x: i32, y: i32, width: i32, height: i32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn the_bar_is_beside_the_window_where_there_is_room() {
        assert_eq!(place(window(700, 100, 450, 900), SCREEN, BAR), (1156, 484));
        // At the right edge of the screen.
        assert_eq!(place(window(1470, 100, 450, 900), SCREEN, BAR), (1420, 484));
        // Over the whole width.
        assert_eq!(place(window(0, 32, 1920, 1048), SCREEN, BAR), (1870, 490));
    }

    #[test]
    fn the_bar_stays_on_the_screen() {
        // Dragged down until only its top is left, and off the top.
        assert_eq!(place(window(700, 1000, 450, 900), SCREEN, BAR).1, 948);
        assert_eq!(place(window(700, -800, 450, 900), SCREEN, BAR).1, 32);
        // Off the right side.
        assert_eq!(place(window(1900, 100, 450, 900), SCREEN, BAR).0, 1850);
    }
}
