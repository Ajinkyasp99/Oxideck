//! Puts everything copied on the laptop on the shelf, except passwords.

use crate::hub::Hub;
use anyhow::{Context, Result, ensure};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::ConnectionExt as _;

/// Password managers add this type to say "don't remember this".
const PASSWORD_HINT: &str = "x-kde-passwordManagerHint";
/// Some programs copy in several steps.
const SETTLE: Duration = Duration::from_millis(150);

/// Watches on its own thread for as long as the program runs.
pub fn watch(hub: Arc<Hub>) {
    thread::spawn(move || {
        if let Err(error) = follow(&hub) {
            eprintln!("copied things don't go to the shelf: {error:#}");
        }
    });
}

fn follow(hub: &Hub) -> Result<()> {
    let display = &hub.places.display;
    let (x, screen) = x11rb::connect(Some(display))?;
    let root = x.setup().roots[screen].root;
    let clipboard = x.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
    x.xfixes_query_version(5, 0)?.reply()?;
    x.xfixes_select_selection_input(root, clipboard, SelectionEventMask::SET_SELECTION_OWNER)?;
    x.flush()?;
    loop {
        let Event::XfixesSelectionNotify(_) = x.wait_for_event()? else {
            continue;
        };
        thread::sleep(SETTLE);
        while x.poll_for_event()?.is_some() {}
        // It syncs what was copied on the phone, also passwords, because it can't tell them apart.
        // Things from the phone only go on the shelf with its Send button.
        let owner = x.get_selection_owner(clipboard)?.reply()?.owner;
        if program(&x, owner).as_deref() == Some("scrcpy") {
            continue;
        }
        let added = copied(display).and_then(|copied| match copied {
            Some((name, content)) => hub.shelf.add(&hub.status().name, name, &content),
            None => Ok(false),
        });
        match added {
            Ok(true) => hub.shelf_changed(),
            Ok(false) => {}
            Err(error) => eprintln!("could not put the copied thing on the shelf: {error:#}"),
        }
    }
}

/// The name of the program that a window belongs to.
fn program(x: &impl Connection, window: u32) -> Option<String> {
    let wanted = ClientIdSpec {
        client: window,
        mask: ClientIdMask::LOCAL_CLIENT_PID,
    };
    let reply = x.res_query_client_ids(&[wanted]).ok()?.reply().ok()?;
    let pid = reply.ids.first()?.value.first()?;
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end().to_owned())
}

/// The copied text or picture, with a file name for it.
fn copied(display: &str) -> Result<Option<(&'static str, Vec<u8>)>> {
    let types = String::from_utf8_lossy(&read(display, "TARGETS")?).into_owned();
    let has = |wanted: &str| types.lines().any(|kind| kind == wanted);
    // Copied files would only give their paths.
    if has(PASSWORD_HINT) || has("text/uri-list") {
        return Ok(None);
    }
    if has("image/png") {
        return Ok(Some(("copied.png", read(display, "image/png")?)));
    }
    if has("UTF8_STRING") {
        return Ok(Some(("text.txt", read(display, "UTF8_STRING")?)));
    }
    Ok(None)
}

fn xclip(display: &str) -> Command {
    let mut command = Command::new("timeout");
    command.args(["5", "xclip", "-display", display, "-selection", "clipboard"]);
    command
}

fn read(display: &str, kind: &str) -> Result<Vec<u8>> {
    let output = xclip(display)
        .args(["-o", "-t", kind])
        .stderr(Stdio::null())
        .output()
        .context("xclip is not installed")?;
    // Nothing is copied any more, or its program closed.
    Ok(if output.status.success() {
        output.stdout
    } else {
        Vec::new()
    })
}

/// Copies a text on the laptop, ready to paste.
pub fn copy(display: &str, text: &str) -> Result<()> {
    // Not through `timeout`: xclip stays behind on purpose to answer programs that paste.
    let mut child = Command::new("xclip")
        .args(["-display", display, "-selection", "clipboard", "-i"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("xclip is not installed")?;
    child
        .stdin
        .take()
        .context("no input")?
        .write_all(text.as_bytes())?;
    ensure!(child.wait()?.success(), "copying failed");
    Ok(())
}
