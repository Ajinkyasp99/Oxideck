//! Copying on the laptop, on a private virtual screen.

mod common;

use common::{Screen, start_hub_with_display};
use oxideck_hub::clipboard;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

/// Copies a text like a normal program does. A password manager also adds a hint.
fn copy(display: &str, text: &str, password: bool) {
    let (display, text) = (display.to_owned(), text.to_owned());
    std::thread::spawn(move || {
        let (x, screen) = x11rb::connect(Some(&display)).unwrap();
        let root = x.setup().roots[screen].root;
        let atom = |name: &str| {
            let reply = x.intern_atom(false, name.as_bytes()).unwrap().reply();
            reply.unwrap().atom
        };
        let (targets, utf8) = (atom("TARGETS"), atom("UTF8_STRING"));
        let mut offered = vec![targets, utf8];
        if password {
            offered.push(atom("x-kde-passwordManagerHint"));
        }
        let owner = x.generate_id().unwrap();
        let (class, events) = (WindowClass::INPUT_ONLY, CreateWindowAux::new());
        x.create_window(0, owner, root, 0, 0, 1, 1, 0, class, 0, &events)
            .unwrap();
        x.set_selection_owner(owner, atom("CLIPBOARD"), 0u32)
            .unwrap();
        x.sync().unwrap();
        // Answers until something else is copied or the screen ends.
        while let Ok(event) = x.wait_for_event() {
            let request = match event {
                Event::SelectionRequest(request) => request,
                Event::SelectionClear(_) => return,
                _ => continue,
            };
            let (window, property) = (request.requestor, request.property);
            let mode = PropMode::REPLACE;
            if request.target == targets {
                x.change_property32(mode, window, property, AtomEnum::ATOM, &offered)
                    .unwrap();
            } else {
                x.change_property8(mode, window, property, utf8, text.as_bytes())
                    .unwrap();
            }
            let done = SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: request.time,
                requestor: window,
                selection: request.selection,
                target: request.target,
                property,
            };
            x.send_event(false, window, EventMask::NO_EVENT, done)
                .unwrap();
            x.flush().unwrap();
        }
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn copied_texts_go_on_the_shelf_but_passwords_do_not() {
    let screen = Screen::start();
    let test = start_hub_with_display(&screen.display).await;
    let mut shelf = test.hub.shelf_items();
    clipboard::watch(test.hub.clone());
    sleep(Duration::from_millis(300)).await;

    for (text, password) in [("first", false), ("hunter2", true), ("last", false)] {
        copy(&screen.display, text, password);
        // Long enough for the hub to have read it.
        sleep(Duration::from_millis(700)).await;
    }

    let texts: Vec<_> = shelf
        .borrow_and_update()
        .iter()
        .map(|item| item.text.clone().unwrap())
        .collect();
    assert_eq!(texts, ["last", "first"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_from_a_device_can_be_pasted_and_is_kept_once() {
    let screen = Screen::start();
    let test = start_hub_with_display(&screen.display).await;
    clipboard::watch(test.hub.clone());
    let (_, mut phone) = test.pair().await;
    sleep(Duration::from_millis(300)).await;

    let add = serde_json::json!({"type": "shelf_add_text", "text": "from the phone"});
    assert_eq!(phone.ask(add).await["type"], "done");

    let display = screen.display.clone();
    let paste = spawn_blocking(move || {
        let mut xclip = Command::new("xclip");
        xclip.args(["-display", &display, "-selection", "clipboard", "-o"]);
        xclip.output().unwrap().stdout
    });
    let pasted = timeout(Duration::from_secs(5), paste).await.unwrap();
    assert_eq!(pasted.unwrap(), b"from the phone");
    sleep(Duration::from_millis(700)).await;
    assert_eq!(test.hub.shelf_items().borrow().len(), 1);
}

/// The window of "Show phone" syncs the phone's clipboard, but doesn't say what is a password there.
#[tokio::test(flavor = "multi_thread")]
async fn what_scrcpy_syncs_from_the_phone_stays_off_the_shelf() {
    let screen = Screen::start();
    let test = start_hub_with_display(&screen.display).await;
    clipboard::watch(test.hub.clone());
    sleep(Duration::from_millis(300)).await;
    let scrcpy = test.dir.path().join("scrcpy");
    let xclip = String::from_utf8(Command::new("which").arg("xclip").output().unwrap().stdout);
    std::fs::copy(xclip.unwrap().trim(), &scrcpy).unwrap();

    let mut sync = Command::new(&scrcpy)
        // In the foreground, like scrcpy. Otherwise its process changes after it connected.
        .args(["-quiet", "-display", &screen.display])
        .args(["-selection", "clipboard"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let text = b"hunter2 from the phone";
    sync.stdin.take().unwrap().write_all(text).unwrap();
    sleep(Duration::from_millis(700)).await;
    assert_eq!(*test.hub.shelf_items().borrow(), []);

    copy(&screen.display, "copied on the laptop", false);
    sleep(Duration::from_millis(700)).await;
    assert_eq!(test.hub.shelf_items().borrow().len(), 1);
    sync.wait().unwrap(); // ends when something else is copied
}
