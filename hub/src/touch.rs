//! Lets the mouse touch the picture of a device that refuses key presses and clicks from the
//! laptop. scrcpy's own way for those devices locks the mouse inside its window. Here the mouse
//! stays free: this watches it over the window and moves the finger on a touchscreen that
//! Android's `hid` program adds to the device.

use crate::buttons::Key;
use crate::phones::adb;
use anyhow::{Context, Result, ensure};
use std::process::Stdio;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Notify, watch};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window};
use x11rb::rust_connection::RustConnection;

/// A touchscreen for one finger. It says it is a pen display, because Linux takes other simple
/// touch devices for a touchpad.
const TOUCHSCREEN: &str = r#"{"id":1,"command":"register","name":"OxiDeck touch","vid":6421,"pid":2,"bus":"usb","descriptor":[5,13,9,2,161,1,9,66,21,0,37,1,117,1,149,1,129,2,149,7,129,3,5,1,38,255,127,117,16,149,1,9,48,129,2,9,49,129,2,192]}
"#;
const LARGEST: f64 = 32_767.0;
/// How long Android may take to add the touchscreen.
const START_LIMIT: Duration = Duration::from_secs(4);
/// The finger is lifted this long after the wheel stopped, so that the page doesn't fly on.
const WHEEL_REST: Duration = Duration::from_millis(120);
/// How far one step of the wheel moves the finger, as a part of the screen's height.
const WHEEL_STEP: f64 = 0.08;
/// It moves there bit by bit, because lists ignore the first movement of a finger.
const GLIDE_EVERY: Duration = Duration::from_millis(12);
const GLIDE_STEP: f64 = 0.02;
/// How many frames it stays still before it is lifted for another stroke. Android would take
/// a finger that is lifted while it moves for a flick.
const STILL: u8 = 6;
/// The wheel stays away from the edges, where a swipe means Home or opens the notifications.
const WHEEL_AREA: (f64, f64) = (0.12, 0.88);
/// The least room for one stroke of the finger.
const WHEEL_ROOM: f64 = 0.16;

type Report = [u8; 5];

/// The device's screen as it is held now.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Screen {
    width: f64,
    height: f64,
    /// Quarter turns from how the device is built.
    turns: u8,
}

impl Screen {
    /// Reads the line that Android itself uses to place touches.
    fn read(dump: &str) -> Option<Self> {
        let line = dump.lines().find(|l| l.contains("Viewport INTERNAL"))?;
        let after = |word| line.split_once(word).map(|(_, rest)| rest);
        let turns: String = after(" orientation=")?
            .chars()
            .take_while(|&c| c != ',')
            .filter(char::is_ascii_digit)
            .collect();
        let frame: Vec<f64> = after("logicalFrame=[")?
            .split_once(']')?
            .0
            .split(',')
            .map_while(|n| n.trim().parse().ok())
            .collect();
        let &[left, top, right, bottom] = frame.as_slice() else {
            return None;
        };
        let (width, height) = (right - left, bottom - top);
        let turns = match turns.parse::<u16>().ok()? {
            turns @ 0..=3 => turns as u8,
            90 => 1,
            180 => 2,
            270 => 3,
            _ => return None,
        };
        (width > 0.0 && height > 0.0).then_some(Self {
            width,
            height,
            turns,
        })
    }

    /// The touchscreen doesn't turn with the picture, so this turns the place back.
    fn report(self, touching: bool, (x, y): (f64, f64)) -> Report {
        let (x, y) = match self.turns {
            1 => (1.0 - y, x),
            2 => (1.0 - x, 1.0 - y),
            3 => (y, 1.0 - x),
            _ => (x, y),
        };
        let [x_low, x_high] = ((x * LARGEST).round() as u16).to_le_bytes();
        let [y_low, y_high] = ((y * LARGEST).round() as u16).to_le_bytes();
        [touching.into(), x_low, x_high, y_low, y_high]
    }
}

/// A place in the window, and the window's size.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spot {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Spot {
    /// Where that is on the picture, from 0 to 1. Beyond the picture's edges it is less or more,
    /// because scrcpy fills the rest of the window with black.
    fn on(self, screen: Screen) -> (f64, f64) {
        let scale = (self.width / screen.width).min(self.height / screen.height);
        let part = |at: f64, space: f64, length: f64| {
            let shown = length * scale;
            (at - (space - shown) / 2.0) / shown
        };
        (
            part(self.x, self.width, screen.width),
            part(self.y, self.height, screen.height),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mouse {
    Down(Spot),
    Move(Spot),
    Up,
    /// 1 is away from the user, which shows what is further up.
    Wheel(Spot, i8),
    Press(Key),
    /// The device may have been turned.
    Look,
}

#[derive(Default)]
enum Finger {
    #[default]
    Away,
    Dragging((f64, f64)),
    Scrolling {
        at: (f64, f64),
        /// How far it still has to go.
        left: f64,
        /// For how many frames it has waited at the end of [`WHEEL_AREA`].
        waited: u8,
        /// Where the mouse is. Every stroke starts there, because the device scrolls what is
        /// under the start.
        mouse: (f64, f64),
    },
    /// Between two strokes of the wheel.
    Lifted {
        mouse: (f64, f64),
        left: f64,
    },
}

impl Finger {
    /// What to tell the touchscreen.
    fn follow(&mut self, mouse: Mouse, screen: Screen) -> Vec<Report> {
        let mut reports = Vec::new();
        match (mouse, &mut *self) {
            (Mouse::Down(spot), _) => {
                reports.extend(self.lift(screen));
                let at @ (x, y) = spot.on(screen);
                if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
                    *self = Self::Dragging(at);
                    reports.push(screen.report(true, at));
                }
            }
            (Mouse::Move(spot), Self::Dragging(_)) => {
                let (x, y) = spot.on(screen);
                let at = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
                *self = Self::Dragging(at);
                reports.push(screen.report(true, at));
            }
            (Mouse::Up, Self::Dragging(_)) => reports.extend(self.lift(screen)),
            (Mouse::Wheel(spot, steps), Self::Away) => {
                let mouse = spot.on(screen);
                if (0.0..=1.0).contains(&mouse.0) {
                    let left = f64::from(steps) * WHEEL_STEP;
                    reports.push(self.start_stroke(mouse, left, screen));
                }
            }
            (
                Mouse::Wheel(spot, steps),
                Self::Scrolling { mouse, left, .. } | Self::Lifted { mouse, left },
            ) => {
                let (x, y) = spot.on(screen);
                *mouse = (x.clamp(0.0, 1.0), y);
                *left = (*left + f64::from(steps) * WHEEL_STEP).clamp(-1.0, 1.0);
            }
            _ => {}
        }
        reports
    }

    fn is_scrolling(&self) -> bool {
        matches!(self, Self::Scrolling { .. } | Self::Lifted { .. })
    }

    fn start_stroke(&mut self, mouse: (f64, f64), left: f64, screen: Screen) -> Report {
        let (top, bottom) = WHEEL_AREA;
        let y = if left > 0.0 {
            mouse.1.clamp(top, bottom - WHEEL_ROOM)
        } else {
            mouse.1.clamp(top + WHEEL_ROOM, bottom)
        };
        let at = (mouse.0, y);
        *self = Self::Scrolling {
            at,
            left,
            waited: 0,
            mouse,
        };
        screen.report(true, at)
    }

    /// The next bit of the way that the wheel asked for. Nothing once it is there.
    fn glide(&mut self, screen: Screen) -> Option<Report> {
        let (top, bottom) = WHEEL_AREA;
        match self {
            Self::Scrolling {
                at,
                left,
                waited,
                mouse,
            } if left.abs() > 1e-6 => {
                let step = left.abs().min((left.abs() / 4.0).max(GLIDE_STEP)) * left.signum();
                if (top..=bottom).contains(&(at.1 + step)) {
                    at.1 += step;
                    *left -= step;
                    *waited = 0;
                } else if *waited < STILL {
                    *waited += 1;
                } else {
                    let (mouse, left) = (*mouse, *left);
                    let report = self.lift(screen);
                    *self = Self::Lifted { mouse, left };
                    return report;
                }
                Some(screen.report(true, *at))
            }
            &mut Self::Lifted { mouse, left } => Some(self.start_stroke(mouse, left, screen)),
            _ => None,
        }
    }

    fn lift(&mut self, screen: Screen) -> Option<Report> {
        match std::mem::take(self) {
            Self::Away | Self::Lifted { .. } => None,
            Self::Dragging(at) | Self::Scrolling { at, .. } => Some(screen.report(false, at)),
        }
    }
}

/// The touchscreen on the device. It goes away when this is dropped.
pub struct Touch {
    serial: String,
    screen: Screen,
    input: ChildStdin,
    _hid: Child,
}

impl Touch {
    /// Fails if the laptop or the device can't do this, before anything is shown.
    pub async fn start(serial: &str) -> Result<Self> {
        // There, a program doesn't learn about the mouse over other windows.
        ensure!(
            std::env::var_os("WAYLAND_DISPLAY").is_none(),
            "needs an X11 desktop"
        );
        raw_mouse(&x11rb::connect(None)?.0)?;
        let mut hid = Command::new("adb")
            .args(["-s", serial, "shell", "hid -"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut input = hid.stdin.take().context("no way to send touches")?;
        input.write_all(TOUCHSCREEN.as_bytes()).await?;
        let added = async {
            loop {
                let device = "dumpsys input | grep -A 14 'Device .*: OxiDeck touch'";
                if adb(&["-s", serial, "shell", device])
                    .await
                    .is_ok_and(|text| is_touchscreen(&text))
                {
                    return;
                }
                sleep(Duration::from_millis(200)).await;
            }
        };
        timeout(START_LIMIT, added)
            .await
            .context("the device doesn't accept a touchscreen")?;
        Ok(Self {
            serial: serial.to_owned(),
            screen: read_screen(serial).await.context("unknown screen")?,
            input,
            _hid: hid,
        })
    }

    /// Touches the device with the mouse over this window, until the window closes.
    pub async fn follow(self, window: Window, keys: UnboundedSender<Key>) -> Result<()> {
        let (tell, mouse) = unbounded_channel();
        let (x, screen) = x11rb::connect(None)?;
        let root = x.setup().roots[screen].root;
        raw_mouse(&x)?;
        let events = EventMask::STRUCTURE_NOTIFY | EventMask::ENTER_WINDOW;
        let events = ChangeWindowAttributesAux::new().event_mask(events);
        x.change_window_attributes(window, &events)?.check()?;
        thread::spawn(move || {
            // It ends when the window or the desktop is gone.
            let _ = watch_mouse(&x, root, window, &tell);
        });
        self.send(mouse, &keys).await
    }

    async fn send(
        mut self,
        mut mouse: UnboundedReceiver<Mouse>,
        keys: &UnboundedSender<Key>,
    ) -> Result<()> {
        let look = Arc::new(Notify::new());
        let (seen, screen) = watch::channel(self.screen);
        let looking = {
            let (look, serial) = (look.clone(), self.serial.clone());
            async move {
                loop {
                    look.notified().await;
                    if let Some(screen) = read_screen(&serial).await {
                        let _ = seen.send(screen);
                    }
                }
            }
        };
        tokio::pin!(looking);
        let mut finger = Finger::default();
        let mut wheel_rests = Instant::now();
        let mut frames = interval(GLIDE_EVERY);
        frames.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let scrolling = finger.is_scrolling();
            let reports = tokio::select! {
                () = &mut looking => return Ok(()),
                next = mouse.recv() => match next {
                    None => return Ok(()),
                    Some(Mouse::Look) => {
                        look.notify_one();
                        continue;
                    }
                    Some(Mouse::Press(key)) => {
                        let _ = keys.send(key);
                        continue;
                    }
                    Some(next) => finger.follow(next, *screen.borrow()),
                },
                _ = frames.tick(), if scrolling => {
                    let reports = finger.glide(*screen.borrow());
                    if reports.is_some() {
                        wheel_rests = Instant::now() + WHEEL_REST;
                        reports.into_iter().collect()
                    } else if Instant::now() >= wheel_rests {
                        finger.lift(*screen.borrow()).into_iter().collect()
                    } else {
                        continue;
                    }
                }
            };
            let lines: String = reports.iter().map(line).collect();
            self.input.write_all(lines.as_bytes()).await?;
        }
    }
}

fn line(report: &Report) -> String {
    format!("{{\"id\":1,\"command\":\"report\",\"report\":{report:?}}}\n")
}

async fn read_screen(serial: &str) -> Option<Screen> {
    let line = "dumpsys input | grep 'Viewport INTERNAL'";
    Screen::read(&adb(&["-s", serial, "shell", line]).await.ok()?)
}

/// Android may take it for a mouse instead. Older versions only give the number.
fn is_touchscreen(device: &str) -> bool {
    const NUMBER: u32 = 0x1002;
    let sources = device
        .lines()
        .find_map(|l| l.trim().strip_prefix("Sources:"));
    sources.is_some_and(|sources| {
        let number = sources.trim().strip_prefix("0x");
        let number = number.and_then(|n| u32::from_str_radix(n, 16).ok());
        sources.contains("TOUCHSCREEN") || number.is_some_and(|n| n & NUMBER == NUMBER)
    })
}

/// Asks for what the mouse does anywhere, which takes nothing away from other programs.
fn raw_mouse(x: &RustConnection) -> Result<()> {
    const ALL_MICE: u16 = 1;
    let version = x.xinput_xi_query_version(2, 2)?.reply()?;
    ensure!(
        (version.major_version, version.minor_version) >= (2, 1),
        "the desktop is too old"
    );
    let mask =
        XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE | XIEventMask::RAW_MOTION;
    let events = xinput::EventMask {
        deviceid: ALL_MICE,
        mask: vec![mask],
    };
    for screen in &x.setup().roots {
        x.xinput_xi_select_events(screen.root, std::slice::from_ref(&events))?
            .check()?;
    }
    Ok(())
}

fn watch_mouse(
    x: &RustConnection,
    root: Window,
    window: Window,
    tell: &UnboundedSender<Mouse>,
) -> Result<()> {
    let mut dragging = false;
    let mut waiting = None;
    loop {
        let event = match waiting.take() {
            Some(event) => event,
            None => x.wait_for_event()?,
        };
        let mouse = match event {
            Event::DestroyNotify(gone) if gone.window == window => return Ok(()),
            Event::ConfigureNotify(_) | Event::EnterNotify(_) => Mouse::Look,
            Event::XinputRawMotion(_) if dragging => {
                // Only the newest place matters.
                while let Some(next) = x.poll_for_event()? {
                    if !matches!(next, Event::XinputRawMotion(_)) {
                        waiting = Some(next);
                        break;
                    }
                }
                Mouse::Move(spot(x, window)?)
            }
            Event::XinputRawButtonRelease(button) if button.detail == 1 && dragging => {
                dragging = false;
                Mouse::Up
            }
            Event::XinputRawButtonPress(button) if is_over(x, root, window)? => {
                match button.detail {
                    1 => {
                        dragging = true;
                        Mouse::Down(spot(x, window)?)
                    }
                    // The same as scrcpy does for other devices.
                    2 => Mouse::Press(Key::Home),
                    3 => Mouse::Press(Key::Back),
                    4 => Mouse::Wheel(spot(x, window)?, 1),
                    5 => Mouse::Wheel(spot(x, window)?, -1),
                    _ => continue,
                }
            }
            _ => continue,
        };
        if tell.send(mouse).is_err() {
            return Ok(());
        }
    }
}

/// Whether the mouse is over the window itself, not over its title bar or something in front.
fn is_over(x: &RustConnection, root: Window, window: Window) -> Result<bool> {
    let mut inside = root;
    while inside != window {
        inside = x.query_pointer(inside)?.reply()?.child;
        if inside == x11rb::NONE {
            return Ok(false);
        }
    }
    Ok(true)
}

fn spot(x: &RustConnection, window: Window) -> Result<Spot> {
    let pointer = x.query_pointer(window)?;
    let size = x.get_geometry(window)?;
    let (pointer, size) = (pointer.reply()?, size.reply()?);
    Ok(Spot {
        x: pointer.win_x.into(),
        y: pointer.win_y.into(),
        width: size.width.into(),
        height: size.height.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: Screen = Screen {
        width: 1080.0,
        height: 2400.0,
        turns: 0,
    };

    /// On a window that is as large as half the phone's screen.
    fn spot(x: f64, y: f64) -> Spot {
        Spot {
            x,
            y,
            width: 540.0,
            height: 1200.0,
        }
    }

    /// Whether it touches, and where in percent.
    fn read(report: &Report) -> (bool, i32, i32) {
        let part = |low, high| f64::from(u16::from_le_bytes([low, high])) / LARGEST * 100.0;
        let [touching, a, b, c, d] = *report;
        let place = (part(a, b).round() as i32, part(c, d).round() as i32);
        (touching == 1, place.0, place.1)
    }

    fn follow(finger: &mut Finger, mouse: Mouse) -> Vec<(bool, i32, i32)> {
        finger.follow(mouse, PHONE).iter().map(read).collect()
    }

    #[test]
    fn a_click_and_a_drag_touch_where_the_mouse_is() {
        let mut finger = Finger::default();

        assert_eq!(follow(&mut finger, Mouse::Move(spot(1.0, 1.0))), []);
        let down = follow(&mut finger, Mouse::Down(spot(270.0, 300.0)));
        assert_eq!(down, [(true, 50, 25)]);
        // The finger stays on the screen when the mouse leaves the window.
        let out = follow(&mut finger, Mouse::Move(spot(900.0, 600.0)));
        assert_eq!(out, [(true, 100, 50)]);
        assert_eq!(follow(&mut finger, Mouse::Up), [(false, 100, 50)]);
        assert_eq!(follow(&mut finger, Mouse::Up), []);
    }

    #[test]
    fn the_black_space_beside_the_picture_is_not_touched() {
        let wide = |x| Spot {
            x,
            y: 600.0,
            width: 1540.0,
            height: 1200.0,
        };
        let mut finger = Finger::default();

        assert_eq!(follow(&mut finger, Mouse::Down(wide(400.0))), []);
        let middle = follow(&mut finger, Mouse::Down(wide(770.0)));
        assert_eq!(middle, [(true, 50, 50)]);
    }

    #[test]
    fn a_turned_device_is_touched_at_the_right_place() {
        // The second one was tried on Android: 25% from the left and 75% from the top.
        for (turns, place) in [(0, (25, 75)), (1, (25, 25)), (2, (75, 25)), (3, (75, 75))] {
            let screen = Screen { turns, ..PHONE };
            let (_, x, y) = read(&screen.report(true, (0.25, 0.75)));
            assert_eq!((x, y), place, "{turns}");
        }
    }

    /// Everything until the finger rests.
    fn glide(finger: &mut Finger) -> Vec<(bool, i32, i32)> {
        std::iter::from_fn(|| finger.glide(PHONE))
            .map(|report| read(&report))
            .collect()
    }

    #[test]
    fn the_wheel_moves_the_finger_bit_by_bit() {
        let mut finger = Finger::default();

        let down = follow(&mut finger, Mouse::Wheel(spot(270.0, 600.0), -1));
        assert_eq!(down, [(true, 50, 50)]);
        assert_eq!(glide(&mut finger), [48, 46, 44, 42].map(|y| (true, 50, y)));
        // A click takes over.
        let click = follow(&mut finger, Mouse::Down(spot(270.0, 300.0)));
        assert_eq!(click, [(false, 50, 42), (true, 50, 25)]);
    }

    #[test]
    fn the_wheel_never_swipes_from_an_edge() {
        for (y, steps) in [(1199.0, -1), (1199.0, 1), (0.0, -1), (0.0, 1)] {
            let mut finger = Finger::default();
            let mut all = follow(&mut finger, Mouse::Wheel(spot(270.0, y), steps));
            for _ in 0..20 {
                all.extend(follow(&mut finger, Mouse::Wheel(spot(270.0, y), steps)));
                all.extend(glide(&mut finger));
            }
            assert!(all.iter().all(|(_, _, y)| (12..=88).contains(y)), "{all:?}");
            assert!(all.iter().any(|(touching, ..)| !touching), "{all:?}");
            for (at, _) in all.iter().enumerate().filter(|(_, r)| !r.0) {
                let before = &all[at - usize::from(STILL)..at];
                assert!(before.iter().all(|r| r.2 == all[at].2), "{before:?}");
            }
        }
    }

    #[test]
    fn every_stroke_of_the_wheel_starts_at_the_mouse() {
        let mut finger = Finger::default();
        let mut all = Vec::new();
        for _ in 0..12 {
            all.extend(follow(&mut finger, Mouse::Wheel(spot(270.0, 600.0), 1)));
        }
        all.extend(glide(&mut finger));

        let starts: Vec<_> = (0..all.len())
            .filter(|&at| all[at].0 && (at == 0 || !all[at - 1].0))
            .map(|at| all[at].2)
            .collect();
        assert!(starts.len() > 1);
        assert!(starts.iter().all(|&y| y == 50), "{starts:?}");
    }

    #[test]
    fn reads_the_screen_as_android_describes_it() {
        let line = "      Viewport INTERNAL: displayId=0, uniqueId=local:46, port=0, orientation=1, \
                    logicalFrame=[0, 0, 2424, 1080], physicalFrame=[0, 0, 2424, 1080], \
                    deviceSize=[2424, 1080], isActive=[1]\n";
        let screen = Screen {
            width: 2424.0,
            height: 1080.0,
            turns: 1,
        };
        assert_eq!(Screen::read(line), Some(screen));
        let word = line.replace("orientation=1", "orientation=Rotation90");
        assert_eq!(Screen::read(&word), Some(screen));
        assert_eq!(Screen::read("Can't find service: input"), None);
    }

    #[test]
    fn notices_when_android_takes_it_for_a_mouse() {
        for (sources, expected) in [
            ("TOUCHSCREEN", true),
            ("0x00001002", true),
            ("MOUSE", false),
            ("0x00002002", false),
        ] {
            let device = format!("  Device 15: OxiDeck touch\n    Sources: {sources}\n");
            assert_eq!(is_touchscreen(&device), expected, "{sources}");
        }
        assert!(!is_touchscreen(""));
    }
}
