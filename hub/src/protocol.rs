//! JSON messages between the hub and the devices. Described in `docs/protocol.md`.

use crate::oxishell::Project;
use crate::sessions::SessionInfo;
use crate::shelf::Item;
use crate::tasks::Task;
use serde::{Deserialize, Serialize};

/// The first message a device sends, answering the hub's `hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Login {
    /// A new device, using the one-time code from the QR picture.
    Pair {
        code: String,
        name: String,
        kind: DeviceKind,
        /// Uncompressed P-256 point, base64.
        public_key: String,
        /// Signature of [`proof_text`], ASN.1, base64.
        signature: String,
    },
    /// A device that is already paired.
    Auth {
        device_id: String,
        signature: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Phone,
    Tablet,
}

/// What a device proves it can sign. It covers the hub's own certificate and a random value, so a
/// signature is useless on another hub or a second time.
pub fn proof_text(hub_id: &str, nonce: &str) -> String {
    format!("oxideck-login-v1:{hub_id}:{nonce}")
}

/// What a device can send once it is logged in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    GetStatus,
    ListFiles {
        /// Relative to the home folder. Empty for the home folder itself.
        path: String,
    },
    /// Turns this connection into a screen connection.
    StartScreen {
        quality: Quality,
        /// The name of the monitor to show, or nothing for all of them.
        #[serde(default)]
        monitor: Option<String>,
    },
    /// Turns this connection into a file download.
    Download {
        path: String,
    },
    /// Turns this connection into a file upload.
    Upload {
        folder: String,
        name: String,
        size: u64,
        /// Allows replacing a file with the same name.
        replace: bool,
    },
    /// Asks for `tasks`, `sessions` and `shelf` now and after every change. Has no other answer.
    Follow,
    /// Answers an agent's request for permission.
    Decide {
        approval: String,
        allow: bool,
    },
    /// Turns this connection into a view of an agent started with `deck`.
    OpenSession {
        id: String,
    },
    /// Turns this connection into a view of OxiShell's projects and tabs.
    OpenOxishell,
    /// Turns this connection into a view of one of OxiShell's terminals. It works like a session.
    OpenPane {
        id: u64,
    },
    ShelfAddText {
        text: String,
    },
    ShelfDelete {
        id: String,
    },
    ShelfClear,
    /// Turns this connection into an upload to the shelf.
    ShelfAdd {
        name: String,
        size: u64,
    },
    /// Turns this connection into a download from the shelf.
    ShelfGet {
        id: String,
    },
    /// Gives something from the shelf to an agent started with `deck`.
    ShelfToSession {
        id: String,
        session: String,
        message: String,
    },
}

/// What a device can send while it shows OxiShell's projects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OxishellMessage {
    NewTab { project: u64 },
}

/// What a device can send on a session connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionMessage {
    /// Types a message and presses Enter.
    Reply { text: String },
    /// Presses one of the keys that [`crate::sessions::Sessions::press`] knows.
    Press { key: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Low,
    Medium,
    High,
}

/// What a device can send on a screen connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ScreenMessage {
    /// One frame was received and shown.
    Shown,
    SetQuality {
        quality: Quality,
    },
    SetMonitor {
        monitor: Option<String>,
    },
    #[serde(untagged)]
    Input(InputMessage),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputMessage {
    /// Puts the pointer somewhere on the picture. 0 to 1, from the top left corner.
    MoveTo {
        x: f32,
        y: f32,
    },
    Button {
        button: MouseButton,
        down: bool,
    },
    /// Mouse wheel steps. Positive is right and down.
    Scroll {
        x: i32,
        y: i32,
    },
    /// Types text as it is.
    Text {
        text: String,
    },
    /// Presses keys together, such as `["ctrl", "c"]`, and lets go of them.
    Keys {
        keys: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// What the hub can send.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubMessage {
    /// Sent first on every connection.
    Hello {
        hub_id: String,
        nonce: String,
    },
    Welcome {
        device_id: String,
        laptop: String,
    },
    /// The hub closes the connection after this.
    Denied {
        reason: DenyReason,
    },
    Status(Status),
    Files {
        path: String,
        files: Vec<FileInfo>,
    },
    /// Sent before the first frame, and again whenever the picture size changes. The next binary
    /// message is a key frame.
    ScreenStarted {
        width: u32,
        height: u32,
        /// The monitor in the picture, or nothing for all of them.
        monitor: Option<String>,
        monitors: Vec<MonitorInfo>,
    },
    /// Sent after every left click: whether something that can be typed into has the keyboard now.
    TextField {
        focused: bool,
    },
    /// The hub closes the connection after this.
    ScreenEnded {
        reason: ScreenEnd,
    },
    DownloadStarted {
        name: String,
        size: u64,
    },
    DownloadFinished {
        sha256: String,
    },
    UploadReady,
    /// Ask the user, then upload again with `replace`.
    FileExists,
    Uploaded {
        path: String,
        sha256: String,
    },
    Done,
    Tasks {
        tasks: Vec<Task>,
    },
    Sessions {
        sessions: Vec<SessionInfo>,
    },
    Shelf {
        items: Vec<Item>,
    },
    ShelfAdded {
        id: String,
        sha256: String,
    },
    /// The recent output of a session. Sent again after every change.
    SessionText {
        text: String,
    },
    /// The hub closes the connection after this.
    SessionEnded,
    /// Everything open in OxiShell. Sent again after every change.
    Oxishell {
        running: bool,
        projects: Vec<Project>,
    },
    /// The terminal of a tab that this device asked for.
    TabOpened {
        pane: u64,
    },
    /// Sent first for a terminal: whether OxiShell's settings let other programs type into it.
    PaneOpened {
        can_type: bool,
    },
    Error {
        message: String,
    },
}

/// One of the laptop's monitors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    /// The name of its connector, such as `eDP-1`.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenEnd {
    /// Someone pressed Disconnect on the laptop.
    DisconnectedOnLaptop,
    CaptureFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenyReason {
    /// The code is wrong, already used or too old.
    BadCode,
    /// Never paired, or removed on the laptop.
    UnknownDevice,
    BadSignature,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The laptop's name on the network.
    pub name: String,
    pub hub_version: String,
    /// Missing on a computer without a battery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<Battery>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}
