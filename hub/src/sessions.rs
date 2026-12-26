//! Agents started with `deck`, which a device can read and type into.

use crate::hub::Hub;
use crate::protocol::{HubMessage, SessionMessage};
use crate::server::{Socket, send};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::{interval, sleep};
use tokio_tungstenite::tungstenite::Message;

const SCROLLBACK: usize = 500;
/// Time for the agent to take in a pasted text before Enter.
pub(crate) const PASTE_PAUSE: Duration = Duration::from_millis(300);
/// Collects quick changes, such as a spinner, into one message.
const SEND_PAUSE: Duration = Duration::from_millis(150);
const PING_EVERY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    /// The program's name, such as `claude`.
    pub program: String,
    pub folder: String,
}

/// What `deck` sends after opening a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromDeck {
    /// Terminal output, base64.
    Output(String),
    Size {
        rows: u16,
        columns: u16,
    },
}

/// What `deck` gets. Base64 text to type into the terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToDeck {
    Input(String),
}

struct Session {
    info: SessionInfo,
    terminal: vt100::Parser,
    input: mpsc::UnboundedSender<Vec<u8>>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
pub struct Sessions(HashMap<String, Session>);

impl Sessions {
    pub fn list(&self) -> Vec<SessionInfo> {
        let mut list: Vec<_> = self.0.values().map(|s| s.info.clone()).collect();
        list.sort_by(|a, b| (&a.folder, &a.id).cmp(&(&b.folder, &b.id)));
        list
    }

    /// Adds a session. The receiver gets what should be typed into it.
    pub fn open(&mut self, info: SessionInfo) -> mpsc::UnboundedReceiver<Vec<u8>> {
        let (input, typed) = mpsc::unbounded_channel();
        let session = Session {
            terminal: terminal(24, 80),
            info,
            input,
            changed: watch::Sender::default(),
        };
        self.0.insert(session.info.id.clone(), session);
        typed
    }

    /// Removes a session whose receiver from [`Sessions::open`] was dropped. A session that `deck`
    /// opened again in the meantime stays.
    pub fn close(&mut self, id: &str) {
        if self
            .0
            .get(id)
            .is_some_and(|session| session.input.is_closed())
        {
            self.0.remove(id);
        }
    }

    pub fn update(&mut self, id: &str, message: FromDeck) {
        let Some(session) = self.0.get_mut(id) else {
            return;
        };
        match message {
            FromDeck::Output(output) => {
                session
                    .terminal
                    .process(&BASE64.decode(output).unwrap_or_default());
            }
            FromDeck::Size { rows, columns } => {
                session
                    .terminal
                    .screen_mut()
                    .set_size(size(rows), size(columns));
            }
        }
        session.changed.send_replace(());
    }

    pub fn follow(&self, id: &str) -> Option<watch::Receiver<()>> {
        self.0.get(id).map(|session| session.changed.subscribe())
    }

    /// The recent output as plain text.
    pub fn text(&mut self, id: &str) -> Option<String> {
        let screen = self.0.get_mut(id)?.terminal.screen_mut();
        let (rows, columns) = screen.size();
        let rows = usize::from(rows.get());
        let mut lines: Vec<String> = Vec::new();
        let mut hidden = screen.scrollback_len();
        while hidden > 0 {
            screen.set_scrollback(hidden);
            let shown = hidden.min(rows);
            lines.extend(screen.rows(0, columns.get()).take(shown));
            hidden -= shown;
        }
        screen.set_scrollback(0);
        lines.extend(screen.rows(0, columns.get()));
        let text: Vec<_> = lines.iter().map(|line| line.trim_end()).collect();
        Some(text.join("\n").trim_end().to_owned())
    }

    /// Types a message without pressing Enter. False if the session is gone.
    pub fn type_text(&self, id: &str, text: &str) -> bool {
        let Some(session) = self.0.get(id) else {
            return false;
        };
        let text = to_type(text, session.terminal.screen().bracketed_paste());
        session.input.send(text.into_bytes()).is_ok()
    }

    /// False if the session is gone or the key is unknown.
    pub fn press(&self, id: &str, key: &str) -> bool {
        let Some(session) = self.0.get(id) else {
            return false;
        };
        let cursor_keys = session.terminal.screen().application_cursor();
        key_bytes(key, cursor_keys)
            .is_some_and(|bytes| session.input.send(bytes.as_bytes().to_vec()).is_ok())
    }
}

/// A message as it can be typed into a terminal without pressing keys. As a paste it keeps its lines,
/// which only programs that ask for it understand.
pub(crate) fn to_type(text: &str, as_paste: bool) -> String {
    // Control characters could act as keys, or end the paste early.
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    if as_paste {
        format!("\x1b[200~{text}\x1b[201~")
    } else {
        text.replace('\n', " ")
    }
}

/// What a terminal gets for a key. Some programs switch to other codes for the arrows.
pub(crate) fn key_bytes(key: &str, cursor_keys: bool) -> Option<&'static str> {
    Some(match key {
        "enter" => "\r",
        "escape" => "\x1b",
        "tab" => "\t",
        "backtab" => "\x1b[Z",
        "interrupt" => "\x03",
        "up" if cursor_keys => "\x1bOA",
        "down" if cursor_keys => "\x1bOB",
        "up" => "\x1b[A",
        "down" => "\x1b[B",
        _ => return None,
    })
}

/// Shows a session on a device until either side ends.
pub async fn run(mut socket: Socket, hub: &Hub, id: &str) -> Result<()> {
    if let Some(mut changed) = hub.with_sessions(|sessions| sessions.follow(id)) {
        changed.mark_changed(); // sends the text as it is now
        let mut sent = None;
        let mut ping = interval(PING_EVERY);
        loop {
            tokio::select! {
                result = changed.changed() => {
                    if result.is_err() {
                        break; // the agent was closed
                    }
                    sleep(SEND_PAUSE).await;
                    changed.borrow_and_update();
                    let text = hub.with_sessions(|sessions| sessions.text(id));
                    if text.is_some() && text != sent {
                        sent.clone_from(&text);
                        let text = text.unwrap_or_default();
                        send(&mut socket, &HubMessage::SessionText { text }).await?;
                    }
                }
                message = socket.next() => {
                    match message.transpose()? {
                        Some(Message::Text(text)) => match serde_json::from_str(&text)? {
                            SessionMessage::Reply { text } => {
                                if reply(hub, id, &text).await.is_err() {
                                    break;
                                }
                            }
                            SessionMessage::Press { key } => {
                                hub.with_sessions(|sessions| sessions.press(id, &key));
                            }
                        },
                        Some(_) => {}
                        None => return Ok(()),
                    }
                }
                _ = ping.tick() => {
                    futures_util::SinkExt::send(&mut socket, Message::Ping(Vec::new().into()))
                        .await?;
                }
            }
        }
    }
    send(&mut socket, &HubMessage::SessionEnded).await?;
    socket.close(None).await?;
    Ok(())
}

async fn reply(hub: &Hub, id: &str, text: &str) -> Result<()> {
    let typed = hub.with_sessions(|sessions| sessions.type_text(id, text));
    ensure!(typed, "this session was closed");
    sleep(PASTE_PAUSE).await;
    hub.with_sessions(|sessions| sessions.press(id, "enter"));
    Ok(())
}

/// Sends something from the shelf to a session, with an optional message.
pub async fn give_file(hub: &Hub, session: &str, item: &str, message: &str) -> Result<()> {
    let path = hub.shelf.path(item)?;
    // Pasted alone, both agents turn a picture's path into the picture itself.
    let path = path.to_string_lossy();
    let typed = hub.with_sessions(|sessions| sessions.type_text(session, &path));
    ensure!(typed, "this session was closed");
    sleep(PASTE_PAUSE).await;
    reply(hub, session, &format!(" {message}")).await
}

fn size(value: u16) -> std::num::NonZeroU16 {
    std::num::NonZeroU16::new(value).unwrap_or(std::num::NonZeroU16::MIN)
}

fn terminal(rows: u16, columns: u16) -> vt100::Parser {
    vt100::Parser::new(size(rows), size(columns), SCROLLBACK)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (Sessions, mpsc::UnboundedReceiver<Vec<u8>>) {
        let mut sessions = Sessions::default();
        let typed = sessions.open(SessionInfo {
            id: "a".into(),
            program: "claude".into(),
            folder: "/work".into(),
        });
        sessions.update(
            "a",
            FromDeck::Size {
                rows: 5,
                columns: 20,
            },
        );
        (sessions, typed)
    }

    fn print(sessions: &mut Sessions, text: &str) {
        sessions.update("a", FromDeck::Output(BASE64.encode(text)));
    }

    #[test]
    fn shows_the_scrolled_away_lines_and_the_screen_without_colours() {
        let (mut sessions, _typed) = session();
        let lines: Vec<_> = (1..=13).map(|n| format!("line {n}")).collect();

        print(
            &mut sessions,
            &format!("\x1b[31m{}\x1b[0m", lines.join("\r\n")),
        );

        assert_eq!(sessions.text("a").unwrap(), lines.join("\n"));
    }

    #[test]
    fn a_message_can_not_press_keys() {
        let (mut sessions, mut typed) = session();

        assert!(sessions.type_text("a", "one\ntwo\x03\x1b[201~"));
        assert_eq!(typed.try_recv().unwrap(), b"one two[201~");

        print(&mut sessions, "\x1b[?2004h");
        assert!(sessions.type_text("a", "one\ntwo\x1b"));
        assert_eq!(typed.try_recv().unwrap(), b"\x1b[200~one\ntwo\x1b[201~");
    }

    #[test]
    fn unknown_keys_and_closed_sessions_are_reported() {
        let (mut sessions, mut typed) = session();

        assert!(sessions.press("a", "enter"));
        assert_eq!(typed.try_recv().unwrap(), b"\r");
        assert!(!sessions.press("a", "self_destruct"));

        sessions.close("a");
        assert!(sessions.press("a", "enter"), "still open");
        drop(typed);
        sessions.close("a");
        assert!(!sessions.type_text("a", "hi"));
        assert!(sessions.text("a").is_none());
    }
}
