//! Tells devices on the network where the hub is, through Avahi (mDNS).

use anyhow::Result;
use std::time::Duration;
use zbus::{Connection, OwnedObjectPath};

const SERVICE: &str = "_oxideck._tcp";
const CHECK_EVERY: Duration = Duration::from_secs(60);
const ANY: i32 = -1;
const IPV4: i32 = 0;

#[zbus::proxy(
    interface = "org.freedesktop.Avahi.Server",
    default_service = "org.freedesktop.Avahi",
    default_path = "/"
)]
trait Avahi {
    fn entry_group_new(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.Avahi.EntryGroup",
    default_service = "org.freedesktop.Avahi"
)]
pub(crate) trait EntryGroup {
    #[allow(clippy::too_many_arguments)] // set by Avahi
    fn add_service(
        &self,
        interface: i32,
        protocol: i32,
        flags: u32,
        name: &str,
        kind: &str,
        domain: &str,
        host: &str,
        port: u16,
        text: &[&[u8]],
    ) -> zbus::Result<()>;
    fn commit(&self) -> zbus::Result<()>;
    fn get_state(&self) -> zbus::Result<i32>;
}

/// Runs forever. Announces again if Avahi restarts.
pub async fn announce(hub_id: &str, port: u16) {
    let mut reported = false;
    loop {
        if let Err(error) = announce_once(hub_id, port).await
            && !reported
        {
            eprintln!("devices can't find this laptop by themselves: {error:#}");
            reported = true;
        }
        tokio::time::sleep(CHECK_EVERY).await;
    }
}

/// Returns when the announcement is lost.
async fn announce_once(hub_id: &str, port: u16) -> Result<()> {
    let bus = Connection::system().await?;
    // The hub's id makes the name unique, and tells the app which laptop this is.
    let name = format!("OxiDeck {}", &hub_id[..16]);
    let id = format!("hub={hub_id}");
    let group = publish(&bus, SERVICE, &name, port, &[id.as_bytes()]).await?;
    loop {
        tokio::time::sleep(CHECK_EVERY).await;
        group.get_state().await?;
    }
}

/// Announces something for as long as the connection to `bus` is open.
pub(crate) async fn publish<'a>(
    bus: &Connection,
    kind: &str,
    name: &str,
    port: u16,
    text: &[&[u8]],
) -> Result<EntryGroupProxy<'a>> {
    let path = AvahiProxy::new(bus).await?.entry_group_new().await?;
    let group = EntryGroupProxy::builder(bus).path(path).build().await?;
    group
        .add_service(ANY, IPV4, 0, name, kind, "", "", port, text)
        .await?;
    group.commit().await?;
    Ok(group)
}
