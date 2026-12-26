//! `deck claude` and `deck codex` start an agent that can also be used from the phone.
//! `deck hook ...` is what the agents' hooks run.

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use oxideck_hub::config::home;
use oxideck_hub::identity::random_id;
use oxideck_hub::local::{Answer, Request, socket_path};
use oxideck_hub::sessions::{FromDeck, SessionInfo, ToDeck};
use oxideck_hub::tasks::{Agent, HookEvent};
use rustix::process::ioctl_tiocsctty;
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{
    OptionalActions, Termios, Winsize, tcgetattr, tcgetwinsize, tcsetattr, tcsetwinsize,
};
use serde_json::json;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tokio::signal::unix::{SignalKind, signal};

const USAGE: &str = "Usage: deck claude [options]
       deck codex [options]

Starts the agent here, and lets your phone and tablet read it and reply to it.";

/// Tells the hooks which session they run in.
const SESSION: &str = "OXIDECK_SESSION";
/// Output that is sent again after the hub was restarted.
const KEEP: usize = 256 * 1024;
const RECONNECT: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("hook") => {
            let agent = match args.next().as_deref() {
                Some("claude") => Agent::Claude,
                Some("codex") => Agent::Codex,
                _ => return ExitCode::SUCCESS,
            };
            // Whatever goes wrong here must never disturb the agent, which then asks as usual.
            let _ = hook(agent);
            ExitCode::SUCCESS
        }
        Some(program @ ("claude" | "codex")) => match run(program, args.collect()) {
            Ok(code) => code,
            Err(error) => {
                eprintln!("Error: {error:#}");
                ExitCode::FAILURE
            }
        },
        Some("--version") => {
            println!("deck {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
    }
}

fn hook(agent: Agent) -> Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let hook = HookEvent {
        agent,
        event: serde_json::from_str(&input)?,
        session: std::env::var(SESSION).ok(),
        pane: std::env::var("OXISHELL_PANE_ID")
            .ok()
            .and_then(|id| id.parse().ok()),
    };
    let asks = hook.name() == "PermissionRequest";
    if agent == Agent::Codex
        && let Some(folder) = codex_folder()
    {
        // Codex tidies its memories there by itself, which is not a task of the user.
        let is_internal = Path::new(hook.folder()).starts_with(&folder);
        if is_internal || (asks && codex_reviews_itself(&folder)) {
            return Ok(());
        }
    }
    let mut hub = UnixStream::connect(socket_path()?)?;
    hub.set_write_timeout(Some(Duration::from_secs(2)))?;
    if !asks {
        hub.set_read_timeout(Some(Duration::from_secs(2)))?;
    }
    writeln!(hub, "{}", serde_json::to_string(&Request::Hook(hook))?)?;
    let mut answer = String::new();
    BufReader::new(hub).read_line(&mut answer)?;
    let Answer::Decision { allow: Some(allow) } = serde_json::from_str(&answer)? else {
        return Ok(());
    };
    let decision = if allow {
        json!({"behavior": "allow"})
    } else {
        json!({"behavior": "deny", "message": "The user denied this from their phone."})
    };
    let output = json!({
        "hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision},
    });
    println!("{output}");
    Ok(())
}

fn codex_folder() -> Option<PathBuf> {
    let folder = std::env::var_os("CODEX_HOME").map(PathBuf::from);
    folder.or_else(|| Some(home().ok()?.join(".codex")))
}

/// With this Codex setting another model answers, not the user.
fn codex_reviews_itself(folder: &Path) -> bool {
    std::fs::read_to_string(folder.join("config.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .is_some_and(|table| {
            table.get("approvals_reviewer").and_then(|v| v.as_str()) == Some("auto_review")
        })
}

/// The terminal's settings, put back when this is dropped.
struct RawTerminal(Termios);

impl RawTerminal {
    fn start() -> Result<Self> {
        let old = tcgetattr(std::io::stdin()).context("deck has to run in a terminal")?;
        let mut raw = old.clone();
        raw.make_raw();
        tcsetattr(std::io::stdin(), OptionalActions::Now, &raw)?;
        Ok(Self(old))
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        let _ = tcsetattr(std::io::stdin(), OptionalActions::Now, &self.0);
    }
}

#[tokio::main(flavor = "current_thread")]
async fn run(program: &str, args: Vec<String>) -> Result<ExitCode> {
    if std::env::var_os(SESSION).is_some() {
        bail!("this terminal already runs inside deck");
    }
    let info = SessionInfo {
        id: random_id(),
        program: program.to_owned(),
        folder: std::env::current_dir()?.display().to_string(),
    };
    let size = tcgetwinsize(std::io::stdin()).context("deck has to run in a terminal")?;
    let (terminal, inner) = open_terminal(size)?;

    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .env(SESSION, &info.id)
        .stdin(Stdio::from(inner.try_clone()?))
        .stdout(Stdio::from(inner.try_clone()?))
        .stderr(Stdio::from(inner));
    // SAFETY: both calls are plain system calls, which are allowed between fork and exec.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()?;
            ioctl_tiocsctty(rustix::stdio::stdin())?;
            Ok(())
        });
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("could not start {program}"))?;
    drop(command); // it holds the inner end, which would keep the terminal open

    let raw = RawTerminal::start()?;
    let link = HubLink::start(info, size, terminal.try_clone()?);
    let mut keyboard = terminal.try_clone()?;
    thread::spawn(move || std::io::copy(&mut std::io::stdin(), &mut keyboard));
    let mut output = terminal.try_clone()?;
    let shown = link.clone();
    let show = thread::spawn(move || {
        let mut buffer = [0; 16 * 1024];
        // Reading fails once the program and everything it started are gone.
        while let Ok(count @ 1..) = output.read(&mut buffer) {
            let mut screen = std::io::stdout().lock();
            if screen.write_all(&buffer[..count]).is_err() || screen.flush().is_err() {
                break;
            }
            shown.output(&buffer[..count]);
        }
    });

    let mut resized = signal(SignalKind::window_change())?;
    let mut closed = signal(SignalKind::hangup())?;
    let mut stopped = signal(SignalKind::terminate())?;
    let status = loop {
        tokio::select! {
            status = child.wait() => break status?,
            _ = resized.recv() => {
                if let Ok(size) = tcgetwinsize(std::io::stdin()) {
                    tcsetwinsize(&terminal, size)?;
                    link.size(size);
                }
            }
            _ = closed.recv() => hang_up(&child),
            _ = stopped.recv() => hang_up(&child),
        }
    };
    // Lets the last output through, but doesn't wait for programs left in the background.
    for _ in 0..20 {
        if show.is_finished() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(raw);
    // Ends at once. The other threads still wait for input.
    std::process::exit(status.code().unwrap_or(1));
}

/// Tells the agent that its terminal is gone.
fn hang_up(child: &tokio::process::Child) {
    let pid = child
        .id()
        .and_then(|id| rustix::process::Pid::from_raw(id.cast_signed()));
    if let Some(pid) = pid {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::HUP);
    }
}

/// A new terminal: the end to read and write, and the end for the program.
fn open_terminal(size: Winsize) -> Result<(File, OwnedFd)> {
    let outer = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
    grantpt(&outer)?;
    unlockpt(&outer)?;
    let path = ptsname(&outer, Vec::new())?;
    let flags = rustix::fs::OFlags::RDWR | rustix::fs::OFlags::NOCTTY | rustix::fs::OFlags::CLOEXEC;
    let inner = rustix::fs::open(path, flags, rustix::fs::Mode::empty())?;
    tcsetwinsize(&outer, size)?;
    Ok((File::from(outer), inner))
}

/// Keeps the hub up to date, and reconnects when it was restarted. The agent never waits for it.
#[derive(Clone)]
struct HubLink {
    queue: mpsc::Sender<News>,
}

enum News {
    Tell(FromDeck),
    /// The hub closed the connection with this number.
    HubLeft(u32),
}

/// What a restarted hub has to be told.
struct Recent {
    size: Winsize,
    output: VecDeque<u8>,
}

impl HubLink {
    fn start(info: SessionInfo, size: Winsize, terminal: File) -> Self {
        let (sender, queue) = mpsc::channel();
        let link = Self { queue: sender };
        let news = link.queue.clone();
        let mut recent = Recent {
            size,
            output: VecDeque::new(),
        };
        thread::spawn(move || {
            for number in 0..=u32::MAX {
                if let Ok(hub) = connect(&info, &recent, &terminal, number, news.clone()) {
                    pass_on(&hub, &queue, &mut recent, number);
                }
                // Keeps collecting while there is no hub.
                let until = Instant::now() + RECONNECT;
                while let Some(left) = until.checked_duration_since(Instant::now()) {
                    if let Ok(News::Tell(message)) = queue.recv_timeout(left) {
                        recent.add(&message);
                    }
                }
            }
        });
        link
    }

    fn output(&self, bytes: &[u8]) {
        let output = FromDeck::Output(BASE64.encode(bytes));
        let _ = self.queue.send(News::Tell(output));
    }

    fn size(&self, size: Winsize) {
        let _ = self.queue.send(News::Tell(size_message(size)));
    }
}

fn size_message(size: Winsize) -> FromDeck {
    FromDeck::Size {
        rows: size.ws_row,
        columns: size.ws_col,
    }
}

impl Recent {
    fn add(&mut self, message: &FromDeck) {
        match message {
            FromDeck::Output(output) => {
                self.output
                    .extend(BASE64.decode(output).unwrap_or_default());
                let surplus = self.output.len().saturating_sub(KEEP);
                self.output.drain(..surplus);
            }
            FromDeck::Size { rows, columns } => {
                self.size.ws_row = *rows;
                self.size.ws_col = *columns;
            }
        }
    }
}

/// Opens the session and brings the hub up to date. What it sends back is typed into `terminal`.
fn connect(
    info: &SessionInfo,
    recent: &Recent,
    terminal: &File,
    number: u32,
    news: mpsc::Sender<News>,
) -> Result<UnixStream> {
    let hub = UnixStream::connect(socket_path()?)?;
    let open = Request::OpenSession(info.clone());
    writeln!(&hub, "{}", serde_json::to_string(&open)?)?;
    send(&hub, &size_message(recent.size))?;
    let output: Vec<u8> = recent.output.iter().copied().collect();
    send(&hub, &FromDeck::Output(BASE64.encode(output)))?;

    let (lines, mut terminal) = (BufReader::new(hub.try_clone()?), terminal.try_clone()?);
    thread::spawn(move || {
        for line in lines.lines().map_while(Result::ok) {
            if let Ok(ToDeck::Input(input)) = serde_json::from_str(&line) {
                let _ = terminal.write_all(&BASE64.decode(input).unwrap_or_default());
            }
        }
        let _ = news.send(News::HubLeft(number));
    });
    Ok(hub)
}

/// Returns when the hub is gone.
fn pass_on(hub: &UnixStream, queue: &mpsc::Receiver<News>, recent: &mut Recent, number: u32) {
    while let Ok(news) = queue.recv() {
        match news {
            News::Tell(message) => {
                recent.add(&message);
                if send(hub, &message).is_err() {
                    return;
                }
            }
            News::HubLeft(left) if left == number => return,
            News::HubLeft(_) => {} // noticed before
        }
    }
}

fn send(mut hub: &UnixStream, message: &FromDeck) -> Result<()> {
    writeln!(hub, "{}", serde_json::to_string(message)?)?;
    Ok(())
}
