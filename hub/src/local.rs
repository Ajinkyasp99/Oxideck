//! Commands from programs on this laptop, over a socket only this user can open.
//!
//! One JSON request per line, one JSON answer per line.

use crate::hub::Hub;
use crate::idle;
use crate::protocol::{DeviceKind, Status};
use crate::sessions::{FromDeck, SessionInfo, ToDeck};
use crate::tasks::{Agent, HookEvent, Task, TaskState};
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::IpAddr;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream as BlockingUnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, Lines};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};

type Input = Lines<tokio::io::BufReader<OwnedReadHalf>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Status,
    Devices,
    RemoveDevice {
        id: String,
    },
    NewPairingLink,
    CancelPairing,
    /// Something an agent's hook reports. The answer to a request for permission can take long.
    Hook(HookEvent),
    /// Turns this connection into a `deck` session: [`FromDeck`] lines in, [`ToDeck`] lines out.
    OpenSession(SessionInfo),
    /// Who is watching the screen.
    Viewers,
    DisconnectViewers,
    Tasks,
    /// Answers a request for permission, like a device can.
    Decide {
        approval: String,
        allow: bool,
    },
    Shelf,
    /// Something in the shelf's folder was added or deleted.
    ShelfChanged,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    Status(Status),
    Devices {
        devices: Vec<DeviceInfo>,
        /// Whether the newest pairing link still works.
        pairing: bool,
    },
    Viewers {
        names: Vec<String>,
    },
    PairingLink {
        link: String,
        seconds: u64,
    },
    Tasks {
        tasks: Vec<Task>,
    },
    Shelf {
        folder: PathBuf,
    },
    /// Nothing if the agent should ask on the laptop.
    Decision {
        allow: Option<bool>,
    },
    Done,
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub connected: bool,
    /// Where it connected from last.
    pub address: Option<IpAddr>,
}

pub fn socket_path() -> Result<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    Ok(Path::new(&dir).join("oxideck.sock"))
}

/// Opens the socket. Only call this while holding the hub's port, which proves no other hub is
/// using the file.
pub fn listen(path: &Path) -> Result<UnixListener> {
    let _ = std::fs::remove_file(path);
    let listener =
        UnixListener::bind(path).with_context(|| format!("could not open {}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

pub async fn serve(listener: UnixListener, hub: Arc<Hub>) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(handle(stream, hub.clone()));
            }
            Err(error) => {
                eprintln!("could not accept a local command: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn handle(stream: UnixStream, hub: Arc<Hub>) -> Result<()> {
    let (read, mut write) = stream.into_split();
    let mut lines = tokio::io::BufReader::new(read).lines();
    while let Some(line) = lines.next_line().await? {
        let answer = match serde_json::from_str(&line) {
            Ok(Request::Hook(hook)) => Answer::Decision {
                allow: follow_hook(&hook, &mut lines, &hub).await,
            },
            Ok(Request::OpenSession(info)) => return run_session(info, lines, write, &hub).await,
            Ok(request) => answer(request, &hub),
            Err(error) => Answer::Error {
                message: error.to_string(),
            },
        };
        let mut text = serde_json::to_string(&answer)?;
        text.push('\n');
        write.write_all(text.as_bytes()).await?;
    }
    Ok(())
}

/// Passes on what a hook says. A request for permission waits for a device's answer.
async fn follow_hook(hook: &HookEvent, lines: &mut Input, hub: &Hub) -> Option<bool> {
    if hook.name() != "PermissionRequest" {
        hub.report(hook);
        return None;
    }
    // Claude Code asks on the laptop at the same time. Codex shows nothing until its hook ends, so
    // it only waits while nobody is at the laptop.
    let blocks_laptop = hook.agent == Agent::Codex;
    let display = &hub.places.display;
    let can_wait =
        !blocks_laptop || (!hub.connected().borrow().is_empty() && idle::is_away(display).await);
    let (id, answer) = hub.ask_permission(hook, can_wait)?;
    let user_is_back = async {
        if blocks_laptop {
            idle::until_back(display).await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        allow = answer => return allow.ok(),
        // The agent stopped the hook, because the question was answered on the laptop.
        _ = lines.next_line() => hub.withdraw(&id, TaskState::Running),
        () = user_is_back => hub.withdraw(&id, TaskState::Waiting),
    }
    None
}

async fn run_session(
    info: SessionInfo,
    mut lines: Input,
    mut write: OwnedWriteHalf,
    hub: &Hub,
) -> Result<()> {
    let id = info.id.clone();
    let mut typed = hub.open_session(info);
    let result = async {
        loop {
            tokio::select! {
                line = lines.next_line() => match line? {
                    Some(line) => {
                        let message: FromDeck = serde_json::from_str(&line)?;
                        hub.update_session(&id, message);
                    }
                    None => return Ok(()),
                },
                Some(bytes) = typed.recv() => {
                    let input = ToDeck::Input(BASE64.encode(bytes));
                    let line = format!("{}\n", serde_json::to_string(&input)?);
                    write.write_all(line.as_bytes()).await?;
                }
            }
        }
    }
    .await;
    drop(typed);
    hub.close_session(&id);
    result
}

fn answer(request: Request, hub: &Hub) -> Answer {
    match request {
        Request::Hook(_) | Request::OpenSession(_) => unreachable!("handled before"),
        Request::Status => Answer::Status(hub.status()),
        Request::Devices => {
            let connected = hub.connected().borrow().clone();
            Answer::Devices {
                devices: hub
                    .devices()
                    .into_iter()
                    .map(|device| DeviceInfo {
                        connected: connected.contains_key(&device.id),
                        address: hub.address(&device.id),
                        id: device.id,
                        name: device.name,
                        kind: device.kind,
                    })
                    .collect(),
                pairing: hub.is_pairing(),
            }
        }
        Request::RemoveDevice { id } => match hub.remove_device(&id) {
            Ok(true) => Answer::Done,
            Ok(false) => Answer::Error {
                message: "there is no such device".into(),
            },
            Err(error) => Answer::Error {
                message: format!("{error:#}"),
            },
        },
        Request::NewPairingLink => {
            let (link, seconds) = hub.new_pairing_link();
            Answer::PairingLink { link, seconds }
        }
        Request::Viewers => Answer::Viewers {
            names: hub.viewers().borrow().clone(),
        },
        Request::DisconnectViewers => {
            hub.disconnect_viewers();
            Answer::Done
        }
        Request::Tasks => Answer::Tasks {
            tasks: hub.tasks().borrow().clone(),
        },
        Request::Decide { approval, allow } if hub.decide(&approval, allow) => Answer::Done,
        Request::Decide { .. } => Answer::Error {
            message: "This was already answered.".into(),
        },
        Request::Shelf => Answer::Shelf {
            folder: hub.shelf.folder.clone(),
        },
        Request::ShelfChanged => {
            hub.shelf_changed();
            Answer::Done
        }
        Request::CancelPairing => {
            hub.cancel_pairing();
            Answer::Done
        }
    }
}

/// Asks the running hub one thing. An `Error` answer becomes an error.
pub fn ask(request: &Request) -> Result<Answer> {
    ask_at(&socket_path()?, request)
}

pub fn ask_at(path: &Path, request: &Request) -> Result<Answer> {
    let mut stream = BlockingUnixStream::connect(path).context("the hub is not running")?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(format!("{}\n", serde_json::to_string(request)?).as_bytes())?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    match serde_json::from_str(&line).context("the hub gave no valid answer")? {
        Answer::Error { message } => bail!(message),
        answer => Ok(answer),
    }
}
