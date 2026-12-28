//! Shows the phone or tablet on the laptop, with adb and scrcpy.

use crate::buttons::{self, Key};
use crate::local::{Answer, Request, ask};
use crate::protocol::DeviceKind;
use crate::touch::Touch;
use anyhow::{Context, Result, bail, ensure};
use futures_util::{StreamExt, stream};
use gtk4::prelude::*;
use gtk4::{Align, Application, ApplicationWindow, Box as Column, Button, Entry, Label};
use gtk4::{Orientation, glib};
use std::cell::Cell;
use std::net::{IpAddr, SocketAddr};
use std::ops::RangeInclusive;
use std::process::{ExitCode, Stdio};
use std::rc::Rc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath};

const CONNECT: &str = "_adb-tls-connect._tcp";
const PAIRING: &str = "_adb-tls-pairing._tcp";
/// How long Avahi may take to list what is on the network.
const SEARCH: Duration = Duration::from_secs(2);
const ADB_LIMIT: Duration = Duration::from_secs(10);
const SEARCH_AGAIN: Duration = Duration::from_secs(2);

/// Android picks a port from here each time Wireless debugging is turned on.
const PORTS: RangeInclusive<u16> = 30_000..=61_000;
/// Enough for all ports of a device on the same Wi-Fi, which takes about 7 seconds.
const PORTS_LIMIT: Duration = Duration::from_secs(20);
const PORTS_AT_ONCE: usize = 400;
const PORT_LIMIT: Duration = Duration::from_millis(1500);
/// What adb says first: `CNXN`, the version, the largest message, and then the length and sum of
/// the text at the end.
const HELLO: &[u8; 31] =
    b"CNXN\x01\0\0\x01\0\0\x10\0\x07\0\0\0\x32\x02\0\0\xbc\xb1\xa7\xb1host::\0";

/// The devices to look for.
#[derive(Clone)]
struct Wanted {
    kind: DeviceKind,
    name: String,
    /// Where paired devices of this kind connected from last.
    addresses: Vec<IpAddr>,
}

pub fn word(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Phone => "phone",
        DeviceKind::Tablet => "tablet",
    }
}

/// Shows the device, and asks for help in a window if it can't be reached.
pub fn run(kind: DeviceKind) -> Result<ExitCode> {
    let Answer::Devices { devices, .. } = ask(&Request::Devices)? else {
        bail!("unexpected answer from the hub");
    };
    let devices: Vec<_> = devices.into_iter().filter(|d| d.kind == kind).collect();
    let device = devices.iter().find(|d| d.connected).or(devices.first());
    let wanted = Wanted {
        kind,
        name: device
            .with_context(|| format!("no {} is paired", word(kind)))?
            .name
            .clone(),
        addresses: devices.iter().filter_map(|d| d.address).collect(),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let ready = runtime.block_on(find(&wanted))?;
    let app = Application::builder()
        .application_id(format!("dev.oxideck.Show.{}", word(kind)))
        .build();
    let shown = Shown::default();
    app.connect_activate(move |app| {
        if let Some(window) = shown.get() {
            let _ = buttons::bring_to_front(window);
        } else if let Some(window) = app.active_window() {
            window.present();
        } else if let Some(serial) = ready.clone() {
            let (app, name, shown) = (app.clone(), wanted.name.clone(), shown.clone());
            let runtime = runtime.handle().clone();
            // Without this the program ends right away, because it has no window of its own yet.
            let running = app.hold();
            glib::spawn_future_local(async move {
                let _running = running;
                if let Err(error) = show(&app, &runtime, &serial, &name, &shown).await {
                    eprintln!("Error: {error:#}");
                }
            });
        } else {
            build(app, &wanted, runtime.handle(), &shown);
        }
    });
    Ok(ExitCode::from(app.run_with_args::<&str>(&[]).get()))
}

/// The window with the picture of the device, while there is one.
type Shown = Rc<Cell<Option<u32>>>;

/// Runs scrcpy with the buttons beside it, until its window is closed.
async fn show(
    app: &Application,
    runtime: &tokio::runtime::Handle,
    serial: &str,
    name: &str,
    shown: &Shown,
) -> Result<()> {
    // Does nothing on the device, but fails where it doesn't let the laptop press keys.
    let press = {
        let serial = serial.to_owned();
        runtime.spawn(async move { adb(&["-s", &serial, "shell", "input keyevent 0"]).await })
    };
    let may_press = press
        .await?
        .is_ok_and(|answer| !answer.contains("Exception"));
    let touch = if may_press {
        None
    } else {
        let serial = serial.to_owned();
        let touch = runtime.spawn(async move { Touch::start(&serial).await });
        touch
            .await?
            .inspect_err(|error| eprintln!("the mouse stays inside the window: {error:#}"))
            .ok()
    };
    let mouse = match touch {
        _ if may_press => Mouse::Clicks,
        Some(_) => Mouse::Touches,
        None => Mouse::Locked,
    };
    let title = title(name, mouse);
    let others = buttons::windows_named(&title).unwrap_or_default();
    let mut scrcpy = {
        let _runtime = runtime.enter();
        Command::new("scrcpy")
            .args(["--serial", serial])
            .args(show_options(mouse))
            .arg(format!("--window-title={title}"))
            .spawn()
            .context("scrcpy is not installed")?
    };
    let mut closed = runtime.spawn(async move { scrcpy.wait().await });
    let keys = {
        let (keys, pressed) = mpsc::unbounded_channel();
        runtime.spawn(send_keys(serial.to_owned(), may_press, pressed));
        keys
    };
    let window = tokio::select! {
        status = &mut closed => {
            ensure!(status??.success(), "{name} can't be shown.");
            return Ok(());
        }
        window = new_window(&title, &others) => window,
    };
    shown.set(Some(window));
    if let Some(touch) = touch {
        runtime.spawn(touch.follow(window, keys.clone()));
    }
    let bar = buttons::open(app, window, &keys);
    let status = closed.await;
    shown.set(None);
    bar.close();
    ensure!(status??.success(), "The connection to {name} ended.");
    Ok(())
}

/// Waits for a window with this title that wasn't there before.
async fn new_window(title: &str, others: &[u32]) -> u32 {
    loop {
        glib::timeout_future(Duration::from_millis(100)).await;
        // Without X11 there is only the picture, without buttons.
        let windows = buttons::windows_named(title).unwrap_or_default();
        if let Some(window) = windows.into_iter().find(|window| !others.contains(window)) {
            return window;
        }
    }
}

/// Keeps one connection open for the buttons, because starting adb for each would take longer.
async fn send_keys(
    serial: String,
    may_press: bool,
    mut pressed: mpsc::UnboundedReceiver<Key>,
) -> Result<()> {
    let program = if may_press { "sh" } else { "hid -" };
    let mut shell = Command::new("adb")
        .args(["-s", &serial, "shell", program])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = shell.stdin.take().context("no way to send keys")?;
    if !may_press {
        input.write_all(REMOTE.as_bytes()).await?;
    }
    while let Some(key) = pressed.recv().await {
        let shell = |command| {
            let serial = &serial;
            async move { adb(&["-s", serial, "shell", command]).await }
        };
        if may_press || !needs_power_button(key) {
            input.write_all(command(key, may_press).as_bytes()).await?;
            continue;
        }
        let awake = shell("dumpsys power")
            .await
            .is_ok_and(|state| state.contains("mWakefulness=Awake"));
        // The power button changes the screen from on to off and back.
        if awake == (key == Key::Lock) {
            input.write_all(command(key, may_press).as_bytes()).await?;
        }
        if key == Key::Unlock {
            // The remote control has no button for this.
            let _ = shell(OPEN_LOCK_SCREEN).await;
        }
    }
    Ok(())
}

/// Android's `hid` program adds a remote control with this. Its buttons work like real ones, even
/// where the laptop may not press keys.
const REMOTE: &str = r#"{"id":1,"command":"register","name":"OxiDeck buttons","vid":6421,"pid":1,"bus":"usb","descriptor":[5,12,9,1,161,1,21,0,38,255,3,25,0,42,255,3,117,16,149,1,129,0,192]}
"#;
/// Swipes the lock screen away, or asks for the PIN if there is one.
const OPEN_LOCK_SCREEN: &str = "wm dismiss-keyguard";

fn needs_power_button(key: Key) -> bool {
    matches!(key, Key::Lock | Key::Unlock)
}

/// What to send for a button: a shell command, or a press and release on the remote control.
fn command(key: Key, may_press: bool) -> String {
    // Android's number for the key, then the remote control's.
    let (code, button) = match key {
        Key::VolumeUp => (24, 0xe9_u16),
        Key::VolumeDown => (25, 0xea),
        // Android ignores the sleep button of a remote control, so this is its power button.
        Key::Lock => (223, 0x30),
        Key::Unlock => (224, 0x30),
        Key::Back => (4, 0x224),
        Key::Home => (3, 0x223),
        Key::Recent => (187, 0x29f),
    };
    if may_press {
        let then = if key == Key::Unlock {
            format!("{OPEN_LOCK_SCREEN} </dev/null\n")
        } else {
            String::new()
        };
        // Without its own input, it could take the next command.
        return format!("input keyevent {code} </dev/null\n{then}");
    }
    let [low, high] = button.to_le_bytes();
    format!(
        "{{\"id\":1,\"command\":\"report\",\"report\":[{low},{high}]}}\n\
         {{\"id\":1,\"command\":\"report\",\"report\":[0,0]}}\n"
    )
}

/// How the laptop's mouse works on the device.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mouse {
    /// scrcpy clicks.
    Clicks,
    /// [`Touch`] does it, where the device refuses clicks. Xiaomi only allows them after another
    /// setting and a restart.
    Touches,
    /// scrcpy acts as a real mouse. That always works, but the mouse stays inside the window.
    Locked,
}

fn title(name: &str, mouse: Mouse) -> String {
    if mouse == Mouse::Locked {
        format!("{name} (press the left Alt key to get the mouse back)")
    } else {
        name.to_owned()
    }
}

/// Without audio, because scrcpy would silence the device itself. The limits keep a tablet with a
/// large and fast display from keeping the laptop busy.
fn show_options(mouse: Mouse) -> Vec<&'static str> {
    let mut options = vec!["--no-audio", "--max-size=1920", "--max-fps=60"];
    // A keyboard that looks like a real one works where key presses are refused.
    match mouse {
        Mouse::Clicks => {}
        Mouse::Touches => options.extend(["--mouse=disabled", "--keyboard=uhid"]),
        Mouse::Locked => options.extend(["--mouse=uhid", "--keyboard=uhid"]),
    }
    options
}

/// The adb name of a device that can be shown right now. Over USB or the network.
async fn find(wanted: &Wanted) -> Result<Option<String>> {
    let services = services(CONNECT).await.unwrap_or_default();
    for service in services {
        if wanted.addresses.contains(&service.ip()) {
            // Fails if this laptop isn't allowed yet, and then it isn't in the list below.
            let _ = adb(&["connect", &service.to_string()]).await;
        }
    }
    for serial in ready_serials(&adb(&["devices"]).await?) {
        if !may_be_wanted(serial, &wanted.addresses) {
            continue;
        }
        let Ok(screen) = adb(&["-s", serial, "shell", "wm size; wm density"]).await else {
            continue;
        };
        if kind_of(&screen) == Some(wanted.kind) {
            return Ok(Some(serial.to_owned()));
        }
    }
    Ok(None)
}

/// Also finds devices that don't announce themselves on the network, which takes longer.
async fn find_silent(wanted: &Wanted) -> Result<Option<String>> {
    let found = find(wanted).await?;
    if found.is_some() {
        return Ok(found);
    }
    for &address in &wanted.addresses {
        if let Some(port) = debugging_port(address, PORTS).await {
            let _ = adb(&["connect", &SocketAddr::new(address, port).to_string()]).await;
        }
    }
    find(wanted).await
}

/// The port where Wireless debugging listens, if it is on.
async fn debugging_port(device: IpAddr, ports: RangeInclusive<u16>) -> Option<u16> {
    let mut open = stream::iter(ports)
        .map(|port| async move {
            let answers = timeout(PORT_LIMIT, asks_for_tls((device, port).into())).await;
            matches!(answers, Ok(Ok(true))).then_some(port)
        })
        .buffer_unordered(PORTS_AT_ONCE)
        .filter_map(|port| async move { port })
        .boxed();
    timeout(PORTS_LIMIT, open.next()).await.ok()?
}

/// Whether Android's debugging program answers there. It wants an encrypted connection next.
async fn asks_for_tls(address: SocketAddr) -> std::io::Result<bool> {
    let mut stream = TcpStream::connect(address).await?;
    stream.write_all(HELLO).await?;
    let mut answer = [0; 4];
    stream.read_exact(&mut answer).await?;
    Ok(&answer == b"STLS")
}

/// Android's own line between phones and tablets, like in the app: 600 dp on the shorter side.
fn kind_of(screen: &str) -> Option<DeviceKind> {
    // A changed size or density comes after the original one.
    let last = |word| {
        let line = screen.lines().rfind(|line| line.contains(word))?;
        Some(line.split_once(": ")?.1.trim())
    };
    let (width, height) = last("size")?.split_once('x')?;
    let shorter = width.parse::<u32>().ok()?.min(height.parse().ok()?);
    let density: u32 = last("density")?.parse().ok()?;
    Some(if shorter * 160 / density.max(1) >= 600 {
        DeviceKind::Tablet
    } else {
        DeviceKind::Phone
    })
}

/// The devices in `adb devices` that can be used.
fn ready_serials(list: &str) -> impl Iterator<Item = &str> {
    list.lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(_, state)| *state == "device")
        .map(|(serial, _)| serial)
}

/// Leaves out emulators and devices at other addresses, which aren't the paired ones.
fn may_be_wanted(serial: &str, addresses: &[IpAddr]) -> bool {
    match serial.parse::<SocketAddr>() {
        Ok(address) => addresses.contains(&address.ip()),
        // What is left is a USB cable. adb's own network names contain a dot.
        Err(_) => !serial.starts_with("emulator-") && !serial.contains(['.', ':']),
    }
}

async fn pair(wanted: &Wanted, code: &str) -> Result<()> {
    ensure!(
        code.len() == 6 && code.bytes().all(|c| c.is_ascii_digit()),
        "The code has 6 digits."
    );
    let kind = word(wanted.kind);
    let service = services(PAIRING)
        .await?
        .into_iter()
        .find(|service| wanted.addresses.contains(&service.ip()))
        .with_context(|| format!("Keep the code open on the {kind} and try again."))?;
    let answer = adb(&["pair", &service.to_string(), code]).await;
    ensure!(
        answer.is_ok_and(|text| text.contains("Successfully paired")),
        "That didn't work. Close the code on the {kind}, open a new one and try again."
    );
    Ok(())
}

pub(crate) async fn adb(args: &[&str]) -> Result<String> {
    let run = Command::new("adb").args(args).kill_on_drop(true).output();
    let output = timeout(ADB_LIMIT, run)
        .await
        .context("adb doesn't answer")?
        .context("adb is not installed")?;
    ensure!(output.status.success(), "adb {} failed", args[0]);
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Avahi's answer about one service.
#[derive(serde::Deserialize, zbus::zvariant::Type)]
struct Resolved {
    _interface: i32,
    _protocol: i32,
    _name: String,
    _kind: String,
    _domain: String,
    _host: String,
    _address_protocol: i32,
    address: String,
    port: u16,
    _text: Vec<Vec<u8>>,
    _flags: u32,
}

/// Address and port of everything on the network that offers this kind of service.
async fn services(kind: &str) -> Result<Vec<SocketAddr>> {
    const ANY: i32 = -1;
    const IPV4: i32 = 0;
    const AVAHI: &str = "org.freedesktop.Avahi";
    const SERVER: &str = "org.freedesktop.Avahi.Server";
    const BROWSER: &str = "org.freedesktop.Avahi.ServiceBrowser";

    let bus = Connection::system().await?;
    // Listens before asking, because the answers start right away.
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(BROWSER)
        .build()?;
    let mut signals = MessageStream::for_match_rule(rule, &bus, None).await?;
    let ask = (ANY, IPV4, kind, "", 0u32);
    let browser: OwnedObjectPath = bus
        .call_method(Some(AVAHI), "/", Some(SERVER), "ServiceBrowserNew", &ask)
        .await?
        .body()
        .deserialize()?;

    let mut found = Vec::new();
    let collect = async {
        while let Some(signal) = signals.next().await {
            let signal = signal?;
            let header = signal.header();
            if header.path().map(|path| path.as_str()) != Some(browser.as_str()) {
                continue;
            }
            match header.member().map(|member| member.as_str()) {
                Some("ItemNew") => {
                    type Item = (i32, i32, String, String, String, u32);
                    let item: Item = signal.body().deserialize()?;
                    found.push(item);
                }
                Some("AllForNow" | "Failure") => break,
                _ => {}
            }
        }
        anyhow::Ok(())
    };
    // Running out of time only means there may be more.
    if let Ok(result) = timeout(SEARCH, collect).await {
        result?;
    }

    let mut addresses = Vec::new();
    for (interface, protocol, name, kind, domain, _) in found {
        let ask = (interface, protocol, name, kind, domain, IPV4, 0u32);
        let resolve = bus.call_method(Some(AVAHI), "/", Some(SERVER), "ResolveService", &ask);
        // A device that just left can't be resolved any more.
        let Ok(Ok(answer)) = timeout(SEARCH, resolve).await else {
            continue;
        };
        let service: Resolved = answer.body().deserialize()?;
        if let Ok(address) = service.address.parse() {
            addresses.push(SocketAddr::new(address, service.port));
        }
    }
    Ok(addresses)
}

/// What the search tells the window.
enum News {
    Found(String),
    Problem(String),
    Paired,
}

fn build(app: &Application, wanted: &Wanted, runtime: &tokio::runtime::Handle, shown: &Shown) {
    let kind = word(wanted.kind);
    let column = Column::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .margin_top(20)
        .margin_bottom(20)
        .margin_start(20)
        .margin_end(20)
        .build();
    let text = |text: &str| {
        Label::builder()
            .label(text)
            .wrap(true)
            .max_width_chars(46)
            .halign(Align::Start)
            .xalign(0.0)
            .build()
    };
    let heading = |title: &str| {
        let label = text(title);
        label.add_css_class("heading");
        label
    };
    column.append(&heading(&format!(
        "Turn on Wireless debugging on the {kind}"
    )));
    column.append(&text(
        "The easiest way: open OxiDeck there, tap the three dots on Home and then Control from \
         the laptop. It opens the right settings.\n\nAndroid turns this off after a restart or when \
         the Wi-Fi changes. This window closes by itself as soon as it works.",
    ));
    column.append(&heading("Only the first time"));
    column.append(&text(&format!(
        "Tap the words Wireless debugging, then Pair device with pairing code. Keep the code open \
         on the {kind} and type it here:"
    )));
    let code = Entry::builder()
        .placeholder_text("6 digits")
        .max_length(6)
        .hexpand(true)
        .build();
    let button = Button::with_label("Pair");
    let row = Column::builder().spacing(8).build();
    row.append(&code);
    row.append(&button);
    column.append(&row);
    let message = text(&format!("Looking for the {kind}…"));
    column.append(&message);
    column.append(&heading("Or use a cable"));
    column.append(&text(&format!(
        "Turn on USB debugging in Developer options and connect the {kind} by USB."
    )));

    let (codes, typed) = mpsc::unbounded_channel();
    let (tell, mut news) = mpsc::unbounded_channel();
    runtime.spawn(search(wanted.clone(), typed, tell));
    let send = {
        let (code, message) = (code.clone(), message.clone());
        move || {
            message.set_label("Pairing…");
            let _ = codes.send(code.text().trim().to_owned());
        }
    };
    let send = std::rc::Rc::new(send);
    button.connect_clicked({
        let send = send.clone();
        move |_| send()
    });
    code.connect_activate(move |_| send());

    let window = ApplicationWindow::builder()
        .application(app)
        .title(format!("Show {kind}"))
        .default_width(420)
        .resizable(false)
        .child(&column)
        .build();
    window.present();

    let (runtime, name) = (runtime.clone(), wanted.name.clone());
    let (app, shown) = (app.clone(), shown.clone());
    glib::spawn_future_local(async move {
        while let Some(news) = news.recv().await {
            match news {
                News::Problem(problem) => message.set_label(&problem),
                News::Paired => {
                    code.set_text("");
                    message.set_label("Paired. Connecting…");
                }
                News::Found(serial) => {
                    window.set_visible(false);
                    if let Err(error) = show(&app, &runtime, &serial, &name, &shown).await {
                        window.set_visible(true);
                        message.set_label(&format!("{error:#}"));
                        continue;
                    }
                    window.close();
                }
            }
        }
    });
}

/// One search, and a pause if it found nothing.
async fn look(wanted: &Wanted) -> Result<Option<String>> {
    let found = find_silent(wanted).await;
    if !matches!(found, Ok(Some(_))) {
        sleep(SEARCH_AGAIN).await;
    }
    found
}

/// Pairs when a code was typed, and looks for the device again and again.
async fn search(
    wanted: Wanted,
    mut typed: mpsc::UnboundedReceiver<String>,
    tell: mpsc::UnboundedSender<News>,
) {
    loop {
        let news = tokio::select! {
            code = typed.recv() => match code {
                Some(code) => match pair(&wanted, &code).await {
                    Ok(()) => News::Paired,
                    Err(error) => News::Problem(error.to_string()),
                },
                None => return,
            },
            found = look(&wanted) => match found {
                Ok(Some(serial)) => {
                    let _ = tell.send(News::Found(serial));
                    return;
                }
                Ok(None) => continue,
                Err(error) => News::Problem(error.to_string()),
            },
        };
        if tell.send(news).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paired_devices_are_shown() {
        let list = "List of devices attached\n\
                    4A111FDJH0001\tdevice\n\
                    4A111FDJH0002\tunauthorized\n\
                    emulator-5554\tdevice\n\
                    192.168.1.30:41234\tdevice\n\
                    192.168.1.99:5555\tdevice\n\
                    adb-4A11-x._adb-tls-connect._tcp\tdevice\n";
        let paired = ["192.168.1.30".parse().unwrap()];

        let shown: Vec<_> = ready_serials(list)
            .filter(|serial| may_be_wanted(serial, &paired))
            .collect();

        assert_eq!(shown, ["4A111FDJH0001", "192.168.1.30:41234"]);
    }

    #[test]
    fn the_mouse_is_only_locked_where_nothing_else_works() {
        for mouse in [Mouse::Clicks, Mouse::Touches] {
            assert!(!show_options(mouse).contains(&"--mouse=uhid"));
            assert_eq!(title("Pad", mouse), "Pad");
        }
        assert!(show_options(Mouse::Touches).contains(&"--keyboard=uhid"));

        let locked = show_options(Mouse::Locked);
        assert!(locked.contains(&"--mouse=uhid") && locked.contains(&"--keyboard=uhid"));
        assert!(title("Pad", Mouse::Locked).contains("left Alt"));
    }

    #[test]
    fn buttons_work_with_and_without_permission_to_press_keys() {
        for (key, shell, [low, high]) in [
            (Key::VolumeUp, "input keyevent 24 </dev/null\n", [0xe9, 0]),
            (Key::VolumeDown, "input keyevent 25 </dev/null\n", [0xea, 0]),
            (Key::Back, "input keyevent 4 </dev/null\n", [0x24, 2]),
            (Key::Home, "input keyevent 3 </dev/null\n", [0x23, 2]),
            (Key::Lock, "input keyevent 223 </dev/null\n", [0x30, 0]),
        ] {
            assert_eq!(command(key, true), shell);
            // The numbers that the USB standard gives these buttons, lower byte first. Then the
            // same button is let go.
            let press = command(key, false);
            assert!(
                press.contains(&format!("[{low},{high}]")),
                "{key:?}: {press}"
            );
            assert!(press.ends_with("[0,0]}\n"), "{press}");
        }
    }

    #[test]
    fn unlocking_wakes_the_screen_and_asks_for_the_pin() {
        let shell = command(Key::Unlock, true);
        assert!(shell.starts_with("input keyevent 224"), "{shell}");
        assert!(shell.contains("wm dismiss-keyguard"), "{shell}");
        assert!(command(Key::Unlock, false).contains("[48,0]"));
    }

    #[test]
    fn tells_phones_from_tablets_like_the_app_does() {
        for (screen, kind) in [
            (
                "Physical size: 1080x2400\nPhysical density: 420\n",
                Some(DeviceKind::Phone),
            ),
            (
                "Physical size: 2560x1600\nPhysical density: 320\n",
                Some(DeviceKind::Tablet),
            ),
            (
                "Physical size: 1080x2400\nPhysical density: 420\nOverride density: 260\n",
                Some(DeviceKind::Tablet),
            ),
            ("error", None),
        ] {
            assert_eq!(kind_of(screen), kind, "{screen}");
        }
    }

    /// Some devices never announce themselves, such as a Redmi Pad 2 Pro.
    #[tokio::test]
    async fn finds_the_debugging_port_of_a_device_that_stays_silent() {
        async fn listen(answer: &'static [u8]) -> u16 {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let mut hello = [0; HELLO.len()];
                    if stream.read_exact(&mut hello).await.is_ok() && hello == *HELLO {
                        let _ = stream.write_all(answer).await;
                    }
                }
            });
            port
        }
        let other = listen(b"HTTP/1.1 400").await;
        let debugging = listen(b"STLS and more").await;
        let device = "127.0.0.1".parse().unwrap();

        let ports = other.min(debugging)..=other.max(debugging);
        assert_eq!(debugging_port(device, ports).await, Some(debugging));
        assert_eq!(debugging_port(device, other..=other).await, None);
    }

    /// Announces on the real network, so it only runs when asked: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "needs Avahi and a network"]
    async fn finds_what_is_announced_on_the_network() {
        let kind = "_oxideck-test._tcp";
        assert_eq!(services(kind).await.unwrap(), []);
        let bus = Connection::system().await.unwrap();
        let _group = crate::discovery::publish(&bus, kind, "OxiDeck test", 4711, &[])
            .await
            .unwrap();
        sleep(Duration::from_secs(2)).await;

        let found = services(kind).await.unwrap();

        assert!(!found.is_empty());
        assert!(found.iter().all(|address| address.port() == 4711));
        let own = crate::network::own_addresses();
        assert!(
            found
                .iter()
                .any(|address| own.iter().any(|ip| address.ip() == *ip)),
            "{found:?}"
        );
    }

    #[test]
    fn a_wrong_code_is_noticed_before_pairing() {
        let wanted = Wanted {
            kind: DeviceKind::Phone,
            name: "Pixel".into(),
            addresses: Vec::new(),
        };
        let runtime = tokio::runtime::Runtime::new().unwrap();
        for code in ["", "12345", "12345a", "1234567"] {
            let error = runtime.block_on(pair(&wanted, code)).unwrap_err();
            assert_eq!(error.to_string(), "The code has 6 digits.");
        }
    }
}
