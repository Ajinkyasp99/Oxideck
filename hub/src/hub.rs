//! What the hub's parts share: settings, pairing and who is connected.

use crate::config::{Config, Device};
use crate::identity::{Identity, random_id, signature_is_valid};
use crate::network;
use crate::pairing::{CODE_LIFETIME, Pairing};
use crate::protocol::{DenyReason, Login, proof_text};
use crate::sessions::{FromDeck, SessionInfo, Sessions};
use crate::shelf::{Item, Shelf};
use crate::status;
use crate::tasks::{HookEvent, Task, TaskState, Tasks};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

/// Longest device name kept, in characters.
const MAX_NAME: usize = 40;

/// Something every connection may need to react to.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    DeviceRemoved(String),
    /// Someone pressed Disconnect on the laptop.
    DisconnectViewers,
}

/// Where the hub finds things. Tests use their own.
pub struct Places {
    pub settings: PathBuf,
    /// The folder whose files are shared.
    pub home: PathBuf,
    /// The X display to show, such as `:0`.
    pub display: String,
    /// The folder with everything on the shelf.
    pub shelf: PathBuf,
    /// The socket of the OxiShell terminal.
    pub oxishell: PathBuf,
    /// The folder where IBus, the desktop's input system, says how to reach it.
    pub input_system: PathBuf,
}

pub struct Hub {
    pub places: Places,
    /// SHA-256 of the hub's certificate.
    pub id: String,
    config: Mutex<Config>,
    pairing: Mutex<Pairing>,
    events: broadcast::Sender<Event>,
    /// Open connections for each device id.
    connected: watch::Sender<HashMap<String, usize>>,
    /// Names of the devices watching the screen right now, one for each connection.
    viewers: watch::Sender<Vec<String>>,
    /// Where each device connected from last.
    addresses: Mutex<HashMap<String, IpAddr>>,
    pub shelf: Shelf,
    tasks: Mutex<Tasks>,
    sessions: Mutex<Sessions>,
    lists: Lists,
}

/// The lists that devices follow, as they are now.
#[derive(Default)]
struct Lists {
    tasks: watch::Sender<Vec<Task>>,
    sessions: watch::Sender<Vec<SessionInfo>>,
    shelf: watch::Sender<Vec<Item>>,
}

fn publish<T: PartialEq>(list: &watch::Sender<T>, new: T) {
    list.send_if_modified(|old| {
        let changed = *old != new;
        *old = new;
        changed
    });
}

/// A panic elsewhere must not lock everyone out.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Hub {
    /// Loads the settings, and creates the hub's certificate on the first run.
    pub fn open(places: Places) -> Result<Arc<Self>> {
        let mut config = Config::load(&places.settings)?;
        if config.identity.is_none() {
            config.identity = Some(Identity::generate()?);
            config.save(&places.settings)?;
        }
        let id = config
            .identity
            .as_ref()
            .context("the hub has no certificate")?
            .fingerprint()?;
        let shelf = Shelf {
            folder: places.shelf.clone(),
        };
        Ok(Arc::new(Self {
            places,
            id,
            config: Mutex::new(config),
            pairing: Mutex::default(),
            events: broadcast::channel(256).0,
            connected: watch::Sender::default(),
            viewers: watch::Sender::default(),
            addresses: Mutex::default(),
            shelf,
            tasks: Mutex::default(),
            sessions: Mutex::default(),
            lists: Lists::default(),
        }))
    }

    pub fn port(&self) -> u16 {
        lock(&self.config).port
    }

    pub fn identity(&self) -> Identity {
        lock(&self.config)
            .identity
            .clone()
            .expect("open() always sets it")
    }

    pub fn devices(&self) -> Vec<Device> {
        lock(&self.config).devices.clone()
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn connected(&self) -> watch::Receiver<HashMap<String, usize>> {
        self.connected.subscribe()
    }

    pub fn viewers(&self) -> watch::Receiver<Vec<String>> {
        self.viewers.subscribe()
    }

    /// Lists a device as watching until the returned value is dropped.
    pub fn count_viewer(self: &Arc<Self>, name: &str) -> ViewerCount {
        self.viewers
            .send_modify(|viewers| viewers.push(name.to_owned()));
        ViewerCount {
            hub: self.clone(),
            name: name.to_owned(),
        }
    }

    pub fn set_address(&self, device_id: &str, address: IpAddr) {
        lock(&self.addresses).insert(device_id.to_owned(), address);
    }

    pub fn address(&self, device_id: &str) -> Option<IpAddr> {
        lock(&self.addresses).get(device_id).copied()
    }

    pub fn tasks(&self) -> watch::Receiver<Vec<Task>> {
        self.lists.tasks.subscribe()
    }

    pub fn sessions(&self) -> watch::Receiver<Vec<SessionInfo>> {
        self.lists.sessions.subscribe()
    }

    pub fn shelf_items(&self) -> watch::Receiver<Vec<Item>> {
        self.shelf_changed(); // files may also have been deleted by hand
        self.lists.shelf.subscribe()
    }

    /// Call this after changing the shelf.
    pub fn shelf_changed(&self) {
        publish(&self.lists.shelf, self.shelf.list());
    }

    fn change_tasks<T>(&self, change: impl FnOnce(&mut Tasks, u64) -> T) -> T {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut tasks = lock(&self.tasks);
        let result = change(&mut tasks, now.map_or(0, |time| time.as_secs()));
        publish(&self.lists.tasks, tasks.list());
        result
    }

    pub fn report(&self, hook: &HookEvent) {
        self.change_tasks(|tasks, now| tasks.apply(hook, now));
    }

    /// See [`Tasks::ask`].
    pub fn ask_permission(
        &self,
        hook: &HookEvent,
        can_wait: bool,
    ) -> Option<(String, oneshot::Receiver<bool>)> {
        self.change_tasks(|tasks, now| tasks.ask(hook, can_wait, now))
    }

    /// See [`Tasks::decide`].
    pub fn decide(&self, approval: &str, allow: bool) -> bool {
        self.change_tasks(|tasks, _| tasks.decide(approval, allow))
    }

    /// See [`Tasks::withdraw`].
    pub fn withdraw(&self, approval: &str, next: TaskState) {
        self.change_tasks(|tasks, _| tasks.withdraw(approval, next));
    }

    /// Opens a session until [`Hub::close_session`]. The receiver gets what to type into it.
    pub fn open_session(&self, info: SessionInfo) -> mpsc::UnboundedReceiver<Vec<u8>> {
        self.with_sessions(|sessions| {
            let typed = sessions.open(info);
            publish(&self.lists.sessions, sessions.list());
            typed
        })
    }

    pub fn close_session(&self, id: &str) {
        self.with_sessions(|sessions| {
            sessions.close(id);
            publish(&self.lists.sessions, sessions.list());
        });
    }

    pub fn update_session(&self, id: &str, message: FromDeck) {
        self.with_sessions(|sessions| sessions.update(id, message));
    }

    pub fn with_sessions<T>(&self, action: impl FnOnce(&mut Sessions) -> T) -> T {
        action(&mut lock(&self.sessions))
    }

    pub fn disconnect_viewers(&self) {
        self.send(Event::DisconnectViewers);
    }

    /// The text inside the QR picture, and how many seconds it works for.
    pub fn new_pairing_link(&self) -> (String, u64) {
        let code = lock(&self.pairing).new_code(Instant::now());
        let hosts: Vec<_> = network::own_addresses()
            .iter()
            .map(ToString::to_string)
            .collect();
        let link = format!(
            "oxideck://pair?host={}&port={}&hub={}&code={code}",
            hosts.join(","),
            self.port(),
            self.id,
        );
        (link, CODE_LIFETIME.as_secs())
    }

    pub fn cancel_pairing(&self) {
        lock(&self.pairing).cancel();
    }

    /// Whether a code is waiting to be used.
    pub fn is_pairing(&self) -> bool {
        lock(&self.pairing).is_waiting(Instant::now())
    }

    /// Decides who is connecting. Pairs the device if it brought a valid code.
    pub fn login(&self, login: Login, nonce: &str) -> Result<Device, DenyReason> {
        let proof = proof_text(&self.id, nonce);
        match login {
            Login::Auth {
                device_id,
                signature,
            } => {
                let device = self
                    .devices()
                    .into_iter()
                    .find(|device| device.id == device_id)
                    .ok_or(DenyReason::UnknownDevice)?;
                if !signature_is_valid(&device.public_key, &proof, &signature) {
                    return Err(DenyReason::BadSignature);
                }
                Ok(device)
            }
            Login::Pair {
                code,
                name,
                kind,
                public_key,
                signature,
            } => {
                if !signature_is_valid(&public_key, &proof, &signature) {
                    return Err(DenyReason::BadSignature);
                }
                if !lock(&self.pairing).redeem(&code, Instant::now()) {
                    return Err(DenyReason::BadCode);
                }
                let device = Device {
                    id: random_id(),
                    name: tidy_name(&name),
                    kind,
                    public_key,
                };
                self.change_config(|config| {
                    // Pairing the same device again replaces its old entry.
                    config
                        .devices
                        .retain(|old| old.public_key != device.public_key);
                    config.devices.push(device.clone());
                })
                .map_err(|error| {
                    eprintln!("could not save the new device: {error:#}");
                    DenyReason::BadCode
                })?;
                Ok(device)
            }
        }
    }

    /// Forgets a device and closes its connections. False if there is no such device.
    pub fn remove_device(&self, id: &str) -> Result<bool> {
        if !self.is_paired(id) {
            return Ok(false);
        }
        self.change_config(|config| config.devices.retain(|device| device.id != id))?;
        self.send(Event::DeviceRemoved(id.to_owned()));
        Ok(true)
    }

    pub fn is_paired(&self, id: &str) -> bool {
        lock(&self.config).devices.iter().any(|d| d.id == id)
    }

    pub fn status(&self) -> crate::protocol::Status {
        status::current()
    }

    pub(crate) fn send(&self, event: Event) {
        // Fails only when nobody is connected.
        let _ = self.events.send(event);
    }

    /// Changes the settings only if they could also be saved.
    fn change_config(&self, change: impl FnOnce(&mut Config)) -> Result<()> {
        let mut config = lock(&self.config);
        let mut new = config.clone();
        change(&mut new);
        new.save(&self.places.settings)?;
        *config = new;
        Ok(())
    }

    /// Counts a connection until the returned value is dropped.
    pub fn count_connection(self: &Arc<Self>, device_id: &str) -> ConnectionCount {
        self.connected.send_modify(|connected| {
            *connected.entry(device_id.to_owned()).or_default() += 1;
        });
        ConnectionCount {
            hub: self.clone(),
            device_id: device_id.to_owned(),
        }
    }
}

pub struct ConnectionCount {
    hub: Arc<Hub>,
    device_id: String,
}

impl Drop for ConnectionCount {
    fn drop(&mut self) {
        self.hub.connected.send_modify(|connected| {
            if let Some(count) = connected.get_mut(&self.device_id) {
                *count -= 1;
                if *count == 0 {
                    connected.remove(&self.device_id);
                }
            }
        });
    }
}

pub struct ViewerCount {
    hub: Arc<Hub>,
    name: String,
}

impl Drop for ViewerCount {
    fn drop(&mut self) {
        self.hub.viewers.send_modify(|viewers| {
            if let Some(position) = viewers.iter().position(|name| *name == self.name) {
                viewers.remove(position);
            }
        });
    }
}

fn tidy_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    match name.trim() {
        "" => "Unnamed device".into(),
        name => name.into(),
    }
}
