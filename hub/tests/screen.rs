//! Uses a private virtual screen (Xvfb), never the real one.
mod common;

use common::{Connection, Screen, TestBus, start_hub_with_display};
use oxideck_hub::screen::MAX_IN_TRANSIT;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::randr::{ConnectionExt as _, MonitorInfo};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// A window that has the keyboard focus and reports what it receives.
struct Target {
    x: RustConnection,
}

impl Target {
    fn open(display: &str) -> Self {
        let (x, screen) = x11rb::connect(Some(display)).unwrap();
        let root = x.setup().roots[screen].root;
        let window = x.generate_id().unwrap();
        let events = CreateWindowAux::new()
            .event_mask(EventMask::KEY_PRESS | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE);
        x.create_window(
            0,
            window,
            root,
            0,
            0,
            1600,
            900,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &events,
        )
        .unwrap();
        x.map_window(window).unwrap();
        x.sync().unwrap();
        x.set_input_focus(InputFocus::PARENT, window, 0u32).unwrap();
        x.sync().unwrap();
        Self { x }
    }

    fn next_event(&self) -> Event {
        for _ in 0..500 {
            match self.x.poll_for_event().unwrap() {
                Some(Event::MappingNotify(_)) => {}
                Some(event) => return event,
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        panic!("nothing arrived");
    }

    fn is_modifier(&self, code: u8) -> bool {
        let map = self
            .x
            .get_keyboard_mapping(code, 1)
            .unwrap()
            .reply()
            .unwrap();
        (0xffe1..=0xffee).contains(&map.keysyms[0])
    }

    /// The symbol of the next key press other than Shift and Ctrl, and which of Shift and Ctrl were held.
    fn next_key(&self) -> (u32, bool, bool) {
        let press = loop {
            match self.next_event() {
                Event::KeyPress(press) if !self.is_modifier(press.detail) => break press,
                Event::KeyPress(_) => {}
                other => panic!("expected a key press, got {other:?}"),
            }
        };
        let shift = press.state.contains(KeyButMask::SHIFT);
        let map = self
            .x
            .get_keyboard_mapping(press.detail, 1)
            .unwrap()
            .reply()
            .unwrap();
        let symbol = map.keysyms[usize::from(shift)];
        (symbol, shift, press.state.contains(KeyButMask::CONTROL))
    }
}

async fn start_screen(connection: &mut Connection, quality: &str) -> Value {
    connection
        .ask(json!({"type": "start_screen", "quality": quality}))
        .await
}

async fn next_frame(connection: &mut Connection) -> Vec<u8> {
    match connection.next().await {
        Message::Binary(frame) => frame.to_vec(),
        other => panic!("expected a frame, got {other}"),
    }
}

/// The next message that isn't a frame.
async fn next_text(connection: &mut Connection) -> Value {
    loop {
        match connection.next().await {
            Message::Text(text) => break serde_json::from_str(&text).unwrap(),
            _ => connection.send(json!({"type": "shown"})).await,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_the_screen_and_waits_for_a_slow_device() {
    let screen = Screen::start();
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;

    let started = start_screen(&mut connection, "low").await;
    assert_eq!(
        (&started["width"], &started["height"]),
        (&json!(1280), &json!(720))
    );
    assert_eq!(started["monitor"], Value::Null);
    assert_eq!(started["monitors"].as_array().unwrap().len(), 1);
    for number in 0..MAX_IN_TRANSIT {
        let frame = next_frame(&mut connection).await;
        assert_eq!(
            frame[0],
            u8::from(number == 0),
            "only the first is a key frame"
        );
        assert_eq!(frame[1..5], [0, 0, 0, 1]);
    }

    let waiting = timeout(Duration::from_millis(500), connection.next()).await;
    assert!(waiting.is_err(), "sent a frame before one was shown");
    connection.send(json!({"type": "shown"})).await;
    next_frame(&mut connection).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn quality_can_change_while_watching() {
    let screen = Screen::start();
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;
    start_screen(&mut connection, "low").await;

    connection
        .send(json!({"type": "set_quality", "quality": "medium"}))
        .await;

    let started = next_text(&mut connection).await;
    assert_eq!(
        (&started["width"], &started["height"]),
        (&json!(1600), &json!(900))
    );
    assert_eq!(next_frame(&mut connection).await[0], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn phone_and_tablet_can_watch_together_and_leave_at_any_time() {
    let screen = Screen::start();
    let hub = start_hub_with_display(&screen.display).await;
    let (_phone, mut stays) = hub.pair().await;
    start_screen(&mut stays, "low").await;
    next_frame(&mut stays).await;

    for _ in 0..4 {
        let (_tablet, mut leaves) = hub.pair().await;
        start_screen(&mut leaves, "medium").await;
        next_frame(&mut leaves).await;
        drop(leaves);
        stays.send(json!({"type": "shown"})).await;
        next_frame(&mut stays).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_laptop_can_disconnect_a_viewer() {
    let screen = Screen::start();
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;
    let mut viewers = hub.hub.viewers();
    start_screen(&mut connection, "low").await;
    assert_eq!(*viewers.borrow_and_update(), ["Test phone"]);

    hub.hub.disconnect_viewers();

    let ended = next_text(&mut connection).await;
    assert_eq!(
        ended,
        json!({"type": "screen_ended", "reason": "disconnected_on_laptop"})
    );
    connection.expect_closed().await;
    viewers.wait_for(|names| names.is_empty()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mouse_and_keyboard_reach_the_laptop() {
    let screen = Screen::start();
    let target = Target::open(&screen.display);
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;
    start_screen(&mut connection, "low").await;

    connection
        .send(json!({"type": "move_to", "x": 0.5, "y": 1.0}))
        .await;
    connection
        .send(json!({"type": "button", "button": "right", "down": true}))
        .await;
    let Event::ButtonPress(press) = target.next_event() else {
        panic!("expected a click");
    };
    assert_eq!((press.detail, press.root_x, press.root_y), (3, 800, 899));

    connection
        .send(json!({"type": "button", "button": "right", "down": false}))
        .await;
    assert!(matches!(target.next_event(), Event::ButtonRelease(_)));

    connection
        .send(json!({"type": "scroll", "x": 0, "y": -1}))
        .await;
    let Event::ButtonPress(wheel) = target.next_event() else {
        panic!("expected a wheel step");
    };
    assert_eq!(wheel.detail, 4);
    target.next_event(); // the wheel's release

    connection
        .send(json!({"type": "text", "text": "aB-_₹\n"}))
        .await;
    for character in "aB-_".chars() {
        assert_eq!(
            target.next_key(),
            (character.into(), "B_".contains(character), false)
        );
    }
    assert_eq!(target.next_key().0, 0x0100_20b9);
    assert_eq!(target.next_key().0, 0xff0d);

    connection
        .send(json!({"type": "keys", "keys": ["ctrl", "c"]}))
        .await;
    assert_eq!(target.next_key(), (0x63, false, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_connection_lets_go_of_the_mouse() {
    let screen = Screen::start();
    let target = Target::open(&screen.display);
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;
    start_screen(&mut connection, "low").await;
    connection
        .send(json!({"type": "button", "button": "left", "down": true}))
        .await;
    assert!(matches!(target.next_event(), Event::ButtonPress(_)));

    drop(connection);

    assert!(matches!(target.next_event(), Event::ButtonRelease(_)));
}

/// Stands in for the desktop's input system, which knows what has the keyboard.
struct InputSystem(&'static str);

#[zbus::interface(name = "org.freedesktop.IBus")]
impl InputSystem {
    #[zbus(property)]
    fn current_input_context(&self) -> zbus::OwnedObjectPath {
        zbus::ObjectPath::try_from(self.0).unwrap().into()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_tells_whether_a_text_field_was_hit() {
    let screen = Screen::start();
    let hub = start_hub_with_display(&screen.display).await;
    let bus = TestBus::start();
    std::fs::create_dir_all(&hub.hub.places.input_system).unwrap();
    let machine = std::fs::read_to_string("/etc/machine-id").unwrap();
    let number = screen.display.trim_start_matches(':');
    std::fs::write(
        (hub.hub.places.input_system).join(format!("{}-unix-{number}", machine.trim())),
        format!(
            "# made by a test\nIBUS_ADDRESS={}\nIBUS_DAEMON_PID=1\n",
            bus.address
        ),
    )
    .unwrap();
    let (_device, mut connection) = hub.pair().await;
    start_screen(&mut connection, "low").await;

    // The first context belongs to IBus itself and means "nothing".
    for (context, focused) in [
        ("/org/freedesktop/IBus/InputContext_7", true),
        ("/org/freedesktop/IBus/InputContext_1", false),
    ] {
        let _system = zbus::connection::Builder::address(bus.address.as_str())
            .name("org.freedesktop.IBus")
            .serve_at("/org/freedesktop/IBus", InputSystem(context))
            .build()
            .await
            .unwrap();
        for down in [true, false] {
            let click = json!({"type": "button", "button": "left", "down": down});
            connection.send(click).await;
        }
        assert_eq!(
            next_text(&mut connection).await,
            json!({"type": "text_field", "focused": focused})
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_still_screen_is_hardly_sent_but_every_change_is_at_once() {
    let screen = Screen::start();
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;
    start_screen(&mut connection, "low").await;
    async fn frames(connection: &mut Connection, time: Duration) -> usize {
        let mut count = 0;
        let _ = timeout(time, async {
            loop {
                next_frame(connection).await;
                connection.send(json!({"type": "shown"})).await;
                count += 1;
            }
        })
        .await;
        count
    }
    frames(&mut connection, Duration::from_secs(1)).await;

    let still = frames(&mut connection, Duration::from_secs(2)).await;
    assert!((1..=4).contains(&still), "{still} frames of a still screen");

    let moving = tokio::spawn(async move {
        let mut count = 0;
        for step in 0..20u8 {
            let x = f32::from(step) / 20.0;
            connection
                .send(json!({"type": "move_to", "x": x, "y": 0.5}))
                .await;
            count += frames(&mut connection, Duration::from_millis(50)).await;
        }
        count
    });
    let moving = moving.await.unwrap();
    assert!(
        moving >= 15,
        "only {moving} frames while the pointer moved for a second"
    );
}

/// Splits the virtual screen into a left monitor of 1000 x 900 and a right one of 600 x 900.
struct TwoMonitors {
    x: RustConnection,
    root: u32,
}

impl TwoMonitors {
    fn split(display: &str) -> Self {
        let (x, screen) = x11rb::connect(Some(display)).unwrap();
        let root = x.setup().roots[screen].root;
        let whole = x.randr_get_monitors(root, true).unwrap().reply().unwrap();
        // The left one takes over the real output, otherwise that stays a monitor of its own.
        let outputs = whole.monitors[0].outputs.clone();
        let monitors = Self { x, root };
        monitors.set("left", 0, 1000, outputs);
        monitors.set("right", 1000, 600, Vec::new());
        monitors
    }

    fn atom(&self, name: &str) -> u32 {
        let atom = self.x.intern_atom(false, name.as_bytes()).unwrap();
        atom.reply().unwrap().atom
    }

    fn set(&self, name: &str, x: i16, width: u16, outputs: Vec<u32>) {
        let monitor = MonitorInfo {
            name: self.atom(name),
            primary: false,
            automatic: false,
            x,
            y: 0,
            width,
            height: 900,
            width_in_millimeters: 300,
            height_in_millimeters: 200,
            outputs,
        };
        let set = self.x.randr_set_monitor(self.root, monitor).unwrap();
        set.check().unwrap();
    }

    fn unplug(&self, name: &str) {
        let name = self.atom(name);
        let delete = self.x.randr_delete_monitor(self.root, name).unwrap();
        delete.check().unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_of_several_monitors_can_be_watched_and_controlled() {
    let screen = Screen::start();
    let _monitors = TwoMonitors::split(&screen.display);
    let target = Target::open(&screen.display);
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;

    let all = start_screen(&mut connection, "medium").await;
    assert_eq!(
        all,
        json!({
            "type": "screen_started", "width": 1600, "height": 900, "monitor": null,
            "monitors": [{"name": "left"}, {"name": "right"}],
        })
    );

    for (monitor, width, middle) in [
        (json!("right"), 600, 1300),
        (json!("left"), 1000, 500),
        (Value::Null, 1600, 800),
    ] {
        connection
            .send(json!({"type": "set_monitor", "monitor": monitor}))
            .await;
        let started = next_text(&mut connection).await;
        assert_eq!(started["monitor"], monitor);
        assert_eq!(
            (&started["width"], &started["height"]),
            (&json!(width), &json!(900))
        );
        assert_eq!(next_frame(&mut connection).await[0], 1);

        connection
            .send(json!({"type": "move_to", "x": 0.5, "y": 0.5}))
            .await;
        for down in [true, false] {
            connection
                .send(json!({"type": "button", "button": "right", "down": down}))
                .await;
        }
        let Event::ButtonPress(press) = target.next_event() else {
            panic!("expected a click");
        };
        assert!(
            press.root_x.abs_diff(middle) <= 1,
            "{} on {monitor}",
            press.root_x
        );
        target.next_event(); // the release
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_monitor_can_be_chosen_at_the_start() {
    let screen = Screen::start();
    let _monitors = TwoMonitors::split(&screen.display);
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;

    let started = connection
        .ask(json!({"type": "start_screen", "quality": "medium", "monitor": "right"}))
        .await;

    assert_eq!(
        (&started["monitor"], &started["width"]),
        (&json!("right"), &json!(600))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn everything_is_shown_again_when_the_monitor_is_unplugged() {
    let screen = Screen::start();
    let monitors = TwoMonitors::split(&screen.display);
    let hub = start_hub_with_display(&screen.display).await;
    let (_device, mut connection) = hub.pair().await;
    connection
        .ask(json!({"type": "start_screen", "quality": "medium", "monitor": "right"}))
        .await;

    monitors.unplug("right");

    let started = next_text(&mut connection).await;
    assert_eq!(started["monitor"], Value::Null);
    assert_eq!(started["width"], 1600);
    assert_eq!(started["monitors"], json!([{"name": "left"}]));
}
