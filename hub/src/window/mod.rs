//! The OxiDeck app on the laptop: devices, agents and the shelf. Runs as its own program and talks
//! to the hub through [`crate::local`].

mod agents;
mod devices;
mod pairing;
mod shelf;

use crate::local::{Answer, Request, ask};
use anyhow::{Result, bail};
use gtk4::prelude::*;
use gtk4::{
    Align, Box as Column, Button, Label, Orientation, PolicyType, ScrolledWindow, Viewport, gio,
    glib,
};
use libadwaita as adw;
use libadwaita::prelude::AdwApplicationWindowExt;
use std::process::Command;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const APP_ID: &str = "dev.oxideck.Hub";
const REFRESH_EVERY: Duration = Duration::from_secs(1);
/// The same colours as the app on the phone and tablet.
const STYLE_LIGHT: &str = "
    @define-color accent_color #a8480f;
    @define-color window_bg_color #f6f2ee;
    @define-color window_fg_color #17191d;
    @define-color headerbar_bg_color #f6f2ee;
    @define-color card_bg_color #ffffff;
    @define-color oxideck_line #e2dad3;
";
const STYLE_DARK: &str = "
    @define-color accent_color #ffa873;
    @define-color window_bg_color #17191d;
    @define-color window_fg_color #f1ede9;
    @define-color headerbar_bg_color #17191d;
    @define-color card_bg_color #22262c;
    @define-color oxideck_line #343a42;
";
const STYLE: &str = "
    @define-color accent_bg_color #f08a4b;
    @define-color accent_fg_color #2b1405;
    .oxideck-card {
        background: @card_bg_color; border: 1px solid @oxideck_line; border-radius: 16px;
        padding: 16px; box-shadow: none;
    }
    .oxideck-card.waiting { border: 2px solid @accent_bg_color; padding: 15px; }
    .oxideck-section { font-size: 1.25em; font-weight: bold; }
    button.oxideck-pair {
        background: transparent; border: 2px dashed @oxideck_line; border-radius: 16px;
        padding: 16px; font-weight: normal;
    }
    button.oxideck-pair:hover { border-color: @accent_bg_color; }
    flowbox > flowboxchild { padding: 0; }
    .oxideck-screen { border: 4px solid @oxideck_line; border-radius: 10px; }
    .oxideck-screen.connected {
        border-color: @accent_bg_color; background: alpha(@accent_bg_color, 0.12);
    }
    .oxideck-state {
        border-radius: 99px; padding: 2px 10px; font-size: 0.85em; font-weight: bold;
        background: alpha(@window_fg_color, 0.08);
    }
    .oxideck-state.waiting { background: @accent_bg_color; color: @accent_fg_color; }
    .oxideck-state.connected, .oxideck-state.done {
        background: alpha(@success_color, 0.16); color: @success_color;
    }
    .oxideck-state.failed { background: alpha(@error_color, 0.16); color: @error_color; }
    .oxideck-request {
        font-family: monospace; padding: 12px; border-radius: 10px;
        background: alpha(@window_fg_color, 0.07);
    }
    .oxideck-shelf { background: transparent; }
    .oxideck-shelf > row {
        background: @card_bg_color; border: 1px solid @oxideck_line; border-radius: 12px;
        margin-bottom: 8px;
    }
    .oxideck-shelf > row:hover { border-color: @accent_bg_color; }
";
/// Narrower than this, the shelf goes below the agents.
const NARROW: &str = "max-width: 860px";

/// `page` is the part to show: `devices`, `agents`, `shelf`, or `pair` for the code that pairs a
/// device.
pub fn run(page: &str) -> glib::ExitCode {
    // The app menu finds the icon and the running app by this name.
    glib::set_prgname(Some(APP_ID));
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let window: Rc<std::cell::OnceCell<Rc<Window>>> = Rc::default();
    app.connect_command_line(move |app, line| {
        let window = window.get_or_init(|| Window::new(app));
        window.main.present();
        match line.arguments().get(1).and_then(|page| page.to_str()) {
            Some("pair") => pairing::open(window),
            Some(page) => window.scroll_to(page),
            None => {}
        }
        glib::ExitCode::SUCCESS
    });
    app.run_with_args(&["oxideck", page])
}

struct Window {
    main: adw::ApplicationWindow,
    title: adw::WindowTitle,
    view: Viewport,
    messages: adw::ToastOverlay,
    stopped: adw::Banner,
    devices: devices::Page,
    agents: agents::Page,
    shelf: shelf::Page,
}

impl Window {
    fn new(app: &adw::Application) -> Rc<Self> {
        load_style();
        let window = Rc::new_cyclic(|window| {
            let devices = devices::Page::new(window);
            let agents = agents::Page::new(window);
            let shelf = shelf::Page::new(window);

            let columns = Column::builder().spacing(24).homogeneous(true).build();
            columns.append(&agents.root);
            columns.append(&shelf.root);
            let everything = Column::builder()
                .orientation(Orientation::Vertical)
                .spacing(28)
                .margin_top(16)
                .margin_bottom(32)
                .margin_start(24)
                .margin_end(24)
                .build();
            everything.append(&devices.root);
            everything.append(&columns);
            let clamp = adw::Clamp::builder()
                .maximum_size(1440)
                .tightening_threshold(1200)
                .child(&everything)
                .build();
            let view = Viewport::builder().child(&clamp).build();
            let scrolled = ScrolledWindow::builder()
                .hscrollbar_policy(PolicyType::Never)
                .vexpand(true)
                .child(&view)
                .build();

            let title = adw::WindowTitle::new("OxiDeck", "");
            let stopped = adw::Banner::builder()
                .title("OxiDeck isn't running, so your devices can't connect.")
                .button_label("Start")
                .build();
            stopped.connect_button_clicked(|_| start_hub());
            let content = Column::new(Orientation::Vertical, 0);
            content.append(&stopped);
            content.append(&scrolled);
            // Files can be dropped anywhere in the window.
            content.add_controller(shelf::drop_target(window));
            let messages = adw::ToastOverlay::new();
            messages.set_child(Some(&content));
            let frame = adw::ToolbarView::new();
            frame.add_top_bar(&adw::HeaderBar::builder().title_widget(&title).build());
            frame.set_content(Some(&messages));
            let main = adw::ApplicationWindow::builder()
                .application(app)
                .title("OxiDeck")
                .icon_name(APP_ID)
                .default_width(1100)
                .default_height(760)
                .width_request(380)
                .height_request(320)
                .content(&frame)
                .build();
            let narrow = adw::BreakpointCondition::parse(NARROW).expect("the condition is valid");
            let narrow = adw::Breakpoint::new(narrow);
            narrow.add_setter(
                &columns,
                "orientation",
                Some(&Orientation::Vertical.to_value()),
            );
            narrow.add_setter(&columns, "homogeneous", Some(&false.to_value()));
            main.add_breakpoint(narrow);
            Self {
                main,
                title,
                view,
                messages,
                stopped,
                devices,
                agents,
                shelf,
            }
        });
        window.refresh();
        glib::timeout_add_local(REFRESH_EVERY, {
            let window = Rc::downgrade(&window);
            move || {
                let Some(window) = window.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                // Nobody sees changes in a minimised window.
                if !window.main.is_suspended() {
                    window.refresh();
                }
                glib::ControlFlow::Continue
            }
        });
        window
    }

    fn refresh(&self) {
        self.stopped.set_revealed(self.load().is_err());
    }

    fn scroll_to(self: &Rc<Self>, page: &str) {
        let part: gtk4::Widget = match page {
            "agents" => self.agents.root.clone().upcast(),
            "shelf" => self.shelf.root.clone().upcast(),
            _ => self.devices.root.clone().upcast(),
        };
        let window = self.clone();
        // A new window has no sizes yet.
        glib::timeout_add_local_once(Duration::from_millis(200), move || {
            window.view.scroll_to(&part, None);
        });
    }

    fn load(&self) -> Result<()> {
        let Answer::Devices { devices, .. } = ask(&Request::Devices)? else {
            bail!("unexpected answer from the hub");
        };
        let Answer::Tasks { tasks } = ask(&Request::Tasks)? else {
            bail!("unexpected answer from the hub");
        };
        let Answer::Shelf { folder } = ask(&Request::Shelf)? else {
            bail!("unexpected answer from the hub");
        };
        let connected = devices.iter().filter(|device| device.connected).count();
        self.title.set_subtitle(&match connected {
            0 => "No devices connected".into(),
            1 => "1 device connected".into(),
            count => format!("{count} devices connected"),
        });
        self.devices.show(devices);
        self.agents.show(tasks);
        self.shelf.show(folder);
        Ok(())
    }

    /// A short message at the bottom.
    fn say(&self, text: &str) {
        let toast = adw::Toast::new("");
        // A name may contain characters with a meaning in markup.
        toast.set_use_markup(false);
        toast.set_title(text);
        self.messages.add_toast(toast);
    }

    fn say_if_failed<T>(&self, result: Result<T>) {
        if let Err(error) = result {
            self.say(&format!("{error:#}"));
        }
    }
}

fn load_style() {
    let provider = gtk4::CssProvider::new();
    let display = gtk4::gdk::Display::default().expect("the app has a display");
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let load = move |style: &adw::StyleManager| {
        let colors = if style.is_dark() {
            STYLE_DARK
        } else {
            STYLE_LIGHT
        };
        provider.load_from_string(&format!("{colors}{STYLE}"));
    };
    let style = adw::StyleManager::default();
    load(&style);
    style.connect_dark_notify(load);
}

fn start_hub() {
    start(Command::new("systemctl").args(["--user", "start", "oxideck-hub.service"]));
}

/// Runs a program without waiting for it.
fn start(command: &mut Command) {
    match command.spawn() {
        // Without this, a finished program would stay behind as a zombie.
        Ok(mut program) => drop(thread::spawn(move || program.wait())),
        Err(error) => eprintln!("could not start {command:?}: {error}"),
    }
}

/// A part of the window: its name, what belongs beside it, and its content.
fn section(title: &str, beside: &[&gtk4::Widget], content: &impl IsA<gtk4::Widget>) -> Column {
    let head = Column::new(Orientation::Horizontal, 8);
    let title = Label::builder()
        .label(title)
        .halign(Align::Start)
        .hexpand(true)
        .css_classes(["oxideck-section"])
        .build();
    head.append(&title);
    for widget in beside {
        head.append(*widget);
    }
    // As high as the buttons that only some of the parts have.
    head.set_height_request(36);
    let section = Column::new(Orientation::Vertical, 10);
    section.append(&head);
    section.append(content);
    section
}

/// Says what will be here, while there is nothing.
fn nothing(icon: &str, text: &str) -> Column {
    let column = Column::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .css_classes(["oxideck-card", "dim-label"])
        .build();
    let image = gtk4::Image::builder()
        .icon_name(icon)
        .pixel_size(36)
        .margin_top(20)
        .build();
    column.append(&image);
    let text = Label::builder()
        .label(text)
        .wrap(true)
        .justify(gtk4::Justification::Center)
        .margin_bottom(20)
        .build();
    column.append(&text);
    column
}

fn state(text: &str, class: &str) -> Label {
    Label::builder()
        .label(text)
        .valign(Align::Center)
        .halign(Align::Center)
        .css_classes(["oxideck-state", class])
        .build()
}

fn icon_button(icon: &str, name: &str) -> Button {
    let button = Button::builder()
        .icon_name(icon)
        .tooltip_text(name)
        .valign(Align::Center)
        .build();
    button.add_css_class("flat");
    button
}

fn dim(text: &str) -> Label {
    let label = Label::builder()
        .label(text)
        .halign(Align::Start)
        .xalign(0.0)
        .ellipsize(gtk4::pango::EllipsizeMode::End)
        .build();
    label.add_css_class("dim-label");
    label
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// How long ago something was, both in seconds since 1970.
fn ago(time: u64, now: u64) -> String {
    let count = |number: u64, unit| {
        let more = if number == 1 { "" } else { "s" };
        format!("{number} {unit}{more} ago")
    };
    match now.saturating_sub(time) / 60 {
        0 => "just now".into(),
        minutes @ 1..60 => count(minutes, "minute"),
        minutes @ 60..1440 => count(minutes / 60, "hour"),
        minutes => count(minutes / 1440, "day"),
    }
}

#[cfg(test)]
mod tests {
    use super::ago;

    #[test]
    fn times_are_easy_to_read() {
        for (seconds, text) in [
            (0, "just now"),
            (59, "just now"),
            (60, "1 minute ago"),
            (59 * 60, "59 minutes ago"),
            (3600, "1 hour ago"),
            (47 * 3600, "1 day ago"),
            (48 * 3600, "2 days ago"),
        ] {
            assert_eq!(ago(1_000_000, 1_000_000 + seconds), text);
        }
        // The clock was changed.
        assert_eq!(ago(2_000_000, 1_000_000), "just now");
    }
}
