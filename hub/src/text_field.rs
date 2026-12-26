//! Finds out whether the laptop is waiting for typed text, so a device can open its keyboard.

use anyhow::{Context, Result};
use std::path::Path;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use zbus::OwnedObjectPath;
use zbus::proxy::CacheProperties;

/// Belongs to IBus itself. It has the focus while no text field does.
const NOTHING: &str = "/org/freedesktop/IBus/InputContext_1";
/// Programs need a moment to react to a click, some more than others.
const LOOK_AFTER: [Duration; 2] = [Duration::from_millis(150), Duration::from_millis(450)];
const LIMIT: Duration = Duration::from_secs(1);

/// Answers after every click. A new click replaces the one before it.
pub async fn after_clicks(
    mut clicks: mpsc::UnboundedReceiver<()>,
    folder: &Path,
    display: &str,
    tell: impl Fn(bool),
) {
    let mut clicked = clicks.recv().await;
    while clicked.is_some() {
        clicked = tokio::select! {
            biased;
            next = clicks.recv() => next,
            focused = look(folder, display) => {
                // Without IBus nobody knows, and then the user opens the keyboard.
                if let Ok(focused) = focused {
                    tell(focused);
                }
                clicks.recv().await
            }
        };
    }
}

async fn look(folder: &Path, display: &str) -> Result<bool> {
    for wait in LOOK_AFTER {
        sleep(wait).await;
        if timeout(LIMIT, is_focused(folder, display)).await?? {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn is_focused(folder: &Path, display: &str) -> Result<bool> {
    let machine = std::fs::read_to_string("/etc/machine-id")?;
    let file = folder.join(file_name(machine.trim(), display));
    let text = std::fs::read_to_string(file).context("IBus is not running")?;
    let address = address(&text).context("IBus has no address")?;
    let bus = zbus::connection::Builder::address(address).build().await?;
    let ibus: zbus::Proxy = zbus::proxy::Builder::new(&bus)
        .destination("org.freedesktop.IBus")
        .path("/org/freedesktop/IBus")
        .interface("org.freedesktop.IBus")
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let context: OwnedObjectPath = ibus.get_property("CurrentInputContext").await?;
    Ok(context.as_str() != NOTHING)
}

/// `:1` and `:1.0` are both number 1.
fn file_name(machine: &str, display: &str) -> String {
    let number = display.rsplit(':').next().unwrap_or_default();
    let number = number.split('.').next().unwrap_or_default();
    format!("{machine}-unix-{number}")
}

fn address(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix("IBUS_ADDRESS="))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_file_for_every_way_to_write_the_display() {
        for display in [":1", ":1.0", "localhost:1.0"] {
            assert_eq!(file_name("abc", display), "abc-unix-1", "{display}");
        }
    }
}
