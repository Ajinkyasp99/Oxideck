//! The projects, tabs and terminals of OxiShell, through its own control socket. It is only asked
//! while a device looks at it.

use crate::hub::Hub;
use crate::protocol::{HubMessage, OxishellMessage, SessionMessage};
use crate::server::{Socket, send};
use crate::sessions::{PASTE_PAUSE, key_bytes, to_type};
use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::{interval, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;

const LIST_EVERY: Duration = Duration::from_millis(1500);
const READ_EVERY: Duration = Duration::from_millis(400);
const PING_EVERY: Duration = Duration::from_secs(30);
const LIMIT: Duration = Duration::from_secs(5);
/// How much of a terminal a device gets.
const LINES: usize = 500;

/// OxiShell calls it a workspace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: u64,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Notifications that were not seen yet.
    pub unread: u64,
    pub tabs: Vec<Tab>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: u64,
    pub name: String,
    pub panes: Vec<Pane>,
}

/// One terminal. A tab has several when it is split.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pane {
    pub id: u64,
    /// What the program in it calls itself.
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// `running`, `waiting` or `idle`. Missing if the agent doesn't tell OxiShell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Where its programs can be reached, such as a web server.
    pub ports: Vec<u16>,
}

pub fn socket_path() -> PathBuf {
    let given = std::env::var_os("OXISHELL_SOCKET").filter(|path| !path.is_empty());
    given.map(PathBuf::from).unwrap_or_else(|| {
        let folder = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
        Path::new(&folder).join("oxishell/oxishell.sock")
    })
}

/// Shows all projects and tabs on a device until it leaves.
pub async fn run(mut socket: Socket, hub: &Hub) -> Result<()> {
    let path = &hub.places.oxishell;
    let mut sent = None;
    let mut look = interval(LIST_EVERY);
    let mut ping = interval(PING_EVERY);
    loop {
        tokio::select! {
            _ = look.tick() => {
                let projects = projects(path).await;
                let message = HubMessage::Oxishell {
                    running: projects.is_ok(),
                    projects: projects.unwrap_or_default(),
                };
                if sent.as_ref() != Some(&message) {
                    send(&mut socket, &message).await?;
                    sent = Some(message);
                }
            }
            message = socket.next() => match message.transpose()? {
                Some(Message::Text(text)) => {
                    let OxishellMessage::NewTab { project } = serde_json::from_str(&text)?;
                    let answer = match call(path, "tab.new", json!({"workspace": project})).await {
                        Ok(tab) => HubMessage::TabOpened {
                            pane: tab["pane"].as_u64().context("no pane")?,
                        },
                        Err(error) => HubMessage::Error { message: error.to_string() },
                    };
                    send(&mut socket, &answer).await?;
                }
                Some(_) => {}
                None => return Ok(()),
            },
            _ = ping.tick() => socket.send(Message::Ping(Vec::new().into())).await?,
        }
    }
}

/// Shows one terminal on a device until either side ends.
pub async fn run_pane(mut socket: Socket, hub: &Hub, id: u64) -> Result<()> {
    let path = &hub.places.oxishell;
    let can_type = can_type(path).await;
    send(&mut socket, &HubMessage::PaneOpened { can_type }).await?;
    let mut sent = None;
    let mut read = interval(READ_EVERY);
    let mut ping = interval(PING_EVERY);
    loop {
        tokio::select! {
            _ = read.tick() => {
                let ask = json!({"pane": id, "lines": LINES});
                let Ok(answer) = call(path, "pane.read", ask).await else {
                    break; // the terminal or OxiShell was closed
                };
                let text = answer["text"].as_str().unwrap_or_default().to_owned();
                if sent.as_ref() != Some(&text) {
                    send(&mut socket, &HubMessage::SessionText { text: text.clone() }).await?;
                    sent = Some(text);
                }
            }
            message = socket.next() => match message.transpose()? {
                Some(Message::Text(text)) => {
                    let done = match serde_json::from_str(&text)? {
                        SessionMessage::Reply { text } => reply(path, id, &text).await,
                        SessionMessage::Press { key } => match key_bytes(&key, false) {
                            Some(bytes) => type_into(path, id, bytes).await,
                            None => Ok(()),
                        },
                    };
                    if let Err(error) = done {
                        let message = error.to_string();
                        send(&mut socket, &HubMessage::Error { message }).await?;
                    }
                }
                Some(_) => {}
                None => return Ok(()),
            },
            _ = ping.tick() => socket.send(Message::Ping(Vec::new().into())).await?,
        }
    }
    send(&mut socket, &HubMessage::SessionEnded).await?;
    socket.close(None).await?;
    Ok(())
}

async fn projects(path: &Path) -> Result<Vec<Project>> {
    #[derive(Deserialize)]
    struct RawProject {
        id: u64,
        name: String,
        branch: Option<String>,
        unread: u64,
        tabs: Vec<RawTab>,
    }
    #[derive(Deserialize)]
    struct RawTab {
        id: u64,
        label: String,
        panes: Vec<u64>,
    }
    let list = call(path, "workspace.list", json!({})).await?;
    let panes = panes(path).await?;
    let tab = |tab: RawTab| Tab {
        id: tab.id,
        name: tab.label,
        panes: (tab.panes.iter())
            .filter_map(|id| panes.iter().find(|pane| pane.id == *id).cloned())
            .collect(),
    };
    let projects: Vec<RawProject> = serde_json::from_value(list)?;
    Ok(projects
        .into_iter()
        .map(|project| Project {
            id: project.id,
            name: project.name,
            branch: project.branch,
            unread: project.unread,
            tabs: project.tabs.into_iter().map(tab).collect(),
        })
        .collect())
}

async fn panes(path: &Path) -> Result<Vec<Pane>> {
    #[derive(Deserialize)]
    struct RawPane {
        id: u64,
        title: Option<String>,
        agent: Option<RawAgent>,
        detected_agent: Option<String>,
        #[serde(default)]
        ports: Vec<u16>,
    }
    #[derive(Deserialize)]
    struct RawAgent {
        agent: String,
        state: String,
    }
    let panes = call(path, "pane.list", json!({})).await?;
    let panes: Vec<RawPane> = serde_json::from_value(panes)?;
    Ok(panes
        .into_iter()
        .map(|pane| {
            let told = pane.agent.filter(|agent| agent.state != "ended");
            let (agent, state) = match told {
                Some(told) => (Some(told.agent), Some(told.state)),
                None => (pane.detected_agent, None),
            };
            Pane {
                id: pane.id,
                title: pane.title.unwrap_or_default(),
                agent,
                state,
                ports: pane.ports,
            }
        })
        .collect())
}

/// Asks for a terminal that can't exist, because OxiShell checks its setting first.
async fn can_type(path: &Path) -> bool {
    let ask = json!({"pane": u64::MAX, "text": ""});
    match call(path, "pane.send", ask).await {
        Ok(_) => true,
        Err(error) => !error.to_string().contains("disabled"),
    }
}

async fn reply(path: &Path, id: u64, text: &str) -> Result<()> {
    // Agents take several lines as one message this way. A shell might not.
    let is_agent = (panes(path).await?.iter()).any(|pane| pane.id == id && pane.agent.is_some());
    type_into(path, id, &to_type(text, is_agent)).await?;
    sleep(PASTE_PAUSE).await;
    type_into(path, id, "\r").await
}

async fn type_into(path: &Path, id: u64, text: &str) -> Result<()> {
    call(path, "pane.send", json!({"pane": id, "text": text})).await?;
    Ok(())
}

async fn call(path: &Path, method: &str, params: Value) -> Result<Value> {
    let ask = async {
        let mut stream = UnixStream::connect(path)
            .await
            .context("OxiShell isn't open")?;
        let request = json!({"id": 1, "method": method, "params": params});
        stream.write_all(format!("{request}\n").as_bytes()).await?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).await?;
        let mut answer: Value = serde_json::from_str(&line)?;
        if answer["ok"] != true {
            bail!("{}", answer["error"].as_str().unwrap_or("unknown error"));
        }
        Ok(answer["result"].take())
    };
    timeout(LIMIT, ask)
        .await
        .context("OxiShell doesn't answer")?
}
