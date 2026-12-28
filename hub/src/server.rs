//! The encrypted WebSocket server that the phone and tablet connect to.

use crate::config::Device;
use crate::hub::{Event, Hub};
use crate::identity::random_id;
use crate::network;
use crate::protocol::{ClientMessage, DenyReason, HubMessage, Login};
use crate::{clipboard, files, oxishell, screen, sessions, shelf};
use anyhow::{Context, Result, ensure};
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{Instant, interval, sleep, timeout};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{StatusCode, header};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{WebSocketStream, accept_hdr_async_with_config};

/// Largest message a device may send.
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024;

/// Encryption, WebSocket setup and login together must finish within this time.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(30);
/// A device that sends nothing for this long, not even an answer to a ping, is gone.
const SILENCE_LIMIT: Duration = Duration::from_secs(75);
/// Connections that may be logging in at the same time. More have to wait.
const MAX_LOGINS: usize = 32;

pub type Socket = WebSocketStream<TlsStream<TcpStream>>;

/// Accepts devices until the task is dropped.
pub async fn serve(listener: TcpListener, hub: Arc<Hub>) -> Result<()> {
    let tls = TlsAcceptor::from(hub.identity().tls_config()?);
    let logins = Arc::new(Semaphore::new(MAX_LOGINS));
    // Dropping the set also ends the devices' tasks.
    let mut connections = JoinSet::new();
    loop {
        let permit = logins.clone().acquire_owned().await?;
        match listener.accept().await {
            Ok((stream, peer)) if network::is_local(peer.ip()) => {
                let (hub, tls) = (hub.clone(), tls.clone());
                connections.spawn(async move {
                    let login = timeout(LOGIN_TIMEOUT, log_in(stream, tls, &hub)).await;
                    drop(permit);
                    if let Ok(Ok(Some((socket, device)))) = login {
                        hub.set_address(&device.id, peer.ip());
                        serve_device(socket, device, hub).await;
                    }
                });
            }
            Ok((_, peer)) => eprintln!("refused {}: not on this network", peer.ip()),
            Err(error) => {
                eprintln!("could not accept a connection: {error}");
                sleep(Duration::from_millis(100)).await;
            }
        }
        while connections.try_join_next().is_some() {}
    }
}

async fn log_in(
    stream: TcpStream,
    tls: TlsAcceptor,
    hub: &Hub,
) -> Result<Option<(Socket, Device)>> {
    stream.set_nodelay(true)?;
    let stream = tls.accept(stream).await?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let mut socket = accept_hdr_async_with_config(stream, refuse_web_pages, Some(config)).await?;

    let nonce = random_id();
    let hello = HubMessage::Hello {
        hub_id: hub.id.clone(),
        nonce: nonce.clone(),
    };
    send(&mut socket, &hello).await?;
    let answer = socket.next().await.context("left before logging in")??;
    let login: Login = serde_json::from_str(answer.to_text()?)?;

    match hub.login(login, &nonce) {
        Ok(device) => Ok(Some((socket, device))),
        Err(reason) => {
            deny(&mut socket, reason).await?;
            Ok(None)
        }
    }
}

async fn deny(socket: &mut Socket, reason: DenyReason) -> Result<(), Error> {
    send(socket, &HubMessage::Denied { reason }).await?;
    socket.close(None).await
}

async fn serve_device(socket: Socket, device: Device, hub: Arc<Hub>) {
    let mut events = hub.events();
    let removed = async {
        loop {
            match events.recv().await {
                Ok(Event::DeviceRemoved(id)) if id == device.id => return,
                Err(RecvError::Lagged(_)) if !hub.is_paired(&device.id) => return,
                Err(RecvError::Closed) => return,
                _ => {}
            }
        }
    };
    // Checked after subscribing, so a removal can't slip in between.
    if !hub.is_paired(&device.id) {
        return;
    }
    let _count = hub.count_connection(&device.id);
    tokio::select! {
        result = talk(socket, &device, &hub) => {
            if let Err(error) = result
                && !is_lost_connection(&error)
            {
                eprintln!("{} disconnected: {error:#}", device.name);
            }
        }
        // Hangs up. The app then learns the reason when it tries to log in again.
        () = removed => {}
    }
}

/// Phones drop connections all the time, so that is not worth a log line.
fn is_lost_connection(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref(),
        Some(Error::Io(_) | Error::ConnectionClosed | Error::AlreadyClosed | Error::Protocol(_))
    )
}

/// Answers a device until it leaves, or until it turns the connection into a screen or a file copy.
async fn talk(mut socket: Socket, device: &Device, hub: &Arc<Hub>) -> Result<()> {
    let welcome = HubMessage::Welcome {
        device_id: device.id.clone(),
        laptop: hub.status().name,
    };
    send(&mut socket, &welcome).await?;

    let (mut tasks, mut sessions) = (hub.tasks(), hub.sessions());
    let mut shelf_items = hub.shelf_items();
    let mut following = false;
    let mut ping = interval(PING_EVERY);
    let mut last_heard = Instant::now();
    loop {
        let message = tokio::select! {
            message = socket.next() => message,
            _ = ping.tick() => {
                ensure!(last_heard.elapsed() < SILENCE_LIMIT, "no answer");
                socket.send(Message::Ping(Vec::new().into())).await?;
                continue;
            }
            Ok(()) = tasks.changed(), if following => {
                let tasks = tasks.borrow_and_update().clone();
                send(&mut socket, &HubMessage::Tasks { tasks }).await?;
                continue;
            }
            Ok(()) = sessions.changed(), if following => {
                let sessions = sessions.borrow_and_update().clone();
                send(&mut socket, &HubMessage::Sessions { sessions }).await?;
                continue;
            }
            Ok(()) = shelf_items.changed(), if following => {
                let items = shelf_items.borrow_and_update().clone();
                send(&mut socket, &HubMessage::Shelf { items }).await?;
                continue;
            }
        };
        let Some(message) = message.transpose()? else {
            return Ok(());
        };
        last_heard = Instant::now();
        let request = match message {
            Message::Text(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
            Message::Binary(_) => Err("binary messages are not supported here".into()),
            _ => continue, // pings and closing are answered by the library
        };
        let reply = match request {
            Ok(ClientMessage::GetStatus) => HubMessage::Status(hub.status()),
            Ok(ClientMessage::ListFiles { path }) => list_files(hub, path).await?,
            Ok(ClientMessage::StartScreen { quality, monitor }) => {
                return screen::run(socket, &device.name, hub.clone(), quality, monitor).await;
            }
            Ok(ClientMessage::Download { path }) => {
                return files::download(socket, hub, &path).await;
            }
            Ok(ClientMessage::Upload {
                folder,
                name,
                size,
                replace,
            }) => return files::upload(socket, hub, &folder, &name, size, replace).await,
            Ok(ClientMessage::Follow) => {
                following = true;
                // Sends all three once.
                tasks.mark_changed();
                sessions.mark_changed();
                shelf_items.mark_changed();
                continue;
            }
            Ok(ClientMessage::Decide { approval, allow }) => {
                if hub.decide(&approval, allow) {
                    let word = if allow { "allowed" } else { "denied" };
                    println!("{} {word} an agent's request", device.name);
                    HubMessage::Done
                } else {
                    HubMessage::Error {
                        message: "This was already answered.".into(),
                    }
                }
            }
            Ok(ClientMessage::OpenSession { id }) => return sessions::run(socket, hub, &id).await,
            Ok(ClientMessage::OpenOxishell) => return oxishell::run(socket, hub).await,
            Ok(ClientMessage::OpenPane { id }) => return oxishell::run_pane(socket, hub, id).await,
            Ok(ClientMessage::ShelfAdd { name, size }) => {
                return shelf::upload(socket, hub, &device.name, &name, size).await;
            }
            Ok(ClientMessage::ShelfGet { id }) => return shelf::download(socket, hub, &id).await,
            Ok(ClientMessage::ShelfToSession {
                id,
                session,
                message,
            }) => {
                let given = sessions::give_file(hub, &session, &id, &message).await;
                done_or_error(given)
            }
            Ok(ClientMessage::ShelfAddText { text }) => {
                let (hub, from) = (hub.clone(), device.name.clone());
                done_or_error(spawn_blocking(move || take_text(&hub, &from, &text)).await?)
            }
            Ok(ClientMessage::ShelfDelete { id }) => {
                let deleted = hub.shelf.delete(&id);
                hub.shelf_changed();
                done_or_error(deleted)
            }
            Ok(ClientMessage::ShelfClear) => {
                let cleared = hub.shelf.clear();
                hub.shelf_changed();
                done_or_error(cleared)
            }
            Err(message) => HubMessage::Error { message },
        };
        send(&mut socket, &reply).await?;
    }
}

fn done_or_error(result: Result<()>) -> HubMessage {
    match result {
        Ok(()) => HubMessage::Done,
        Err(error) => HubMessage::Error {
            message: error.to_string(),
        },
    }
}

/// A text sent from a device goes on the shelf, and can be pasted on the laptop right away.
fn take_text(hub: &Hub, from: &str, text: &str) -> Result<()> {
    hub.shelf.add_text(from, text)?;
    hub.shelf_changed();
    if let Err(error) = clipboard::copy(&hub.places.display, text) {
        eprintln!("could not copy the text on the laptop: {error:#}");
    }
    Ok(())
}

async fn list_files(hub: &Arc<Hub>, path: String) -> Result<HubMessage> {
    let hub = hub.clone();
    let answer = spawn_blocking(move || match files::list(&hub.places.home, &path) {
        Ok(files) => HubMessage::Files { path, files },
        Err(error) => HubMessage::Error {
            message: error.to_string(),
        },
    });
    Ok(answer.await?)
}

pub async fn send(socket: &mut Socket, message: &HubMessage) -> Result<(), Error> {
    socket.send(to_message(message)).await
}

pub fn to_message(message: &HubMessage) -> Message {
    let text = serde_json::to_string(message).expect("hub messages are always valid JSON");
    Message::text(text)
}

/// Browsers always say which page is connecting. The OxiDeck app never sends this header.
#[allow(clippy::result_large_err)] // the WebSocket library sets this type
fn refuse_web_pages(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    if !request.headers().contains_key(header::ORIGIN) {
        return Ok(response);
    }
    let mut refusal = ErrorResponse::new(None);
    *refusal.status_mut() = StatusCode::FORBIDDEN;
    Err(refusal)
}
