//! Whether someone is using the laptop.

use anyhow::Result;
use std::time::Duration;
use tokio::task::spawn_blocking;
use tokio::time::sleep;
use x11rb::connection::Connection;
use x11rb::protocol::screensaver::ConnectionExt;

const AWAY_AFTER: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_millis(500);

/// Time since the mouse or keyboard was used last.
fn idle_time(display: &str) -> Result<Duration> {
    let (x, screen) = x11rb::connect(Some(display))?;
    let root = x.setup().roots[screen].root;
    let info = x.screensaver_query_info(root)?.reply()?;
    Ok(Duration::from_millis(info.ms_since_user_input.into()))
}

/// Zero if it can't be found out, so nothing ever waits for someone who is there.
async fn idle(display: &str) -> Duration {
    let display = display.to_owned();
    let idle = spawn_blocking(move || idle_time(&display).unwrap_or_default());
    idle.await.unwrap_or_default()
}

pub async fn is_away(display: &str) -> bool {
    idle(display).await >= AWAY_AFTER
}

/// Returns as soon as someone uses the mouse or keyboard.
pub async fn until_back(display: &str) {
    while idle(display).await >= CHECK_EVERY * 2 {
        sleep(CHECK_EVERY).await;
    }
}
