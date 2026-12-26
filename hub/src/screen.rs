//! Streams the laptop screen to one device and applies the input it sends back.
//!
//! Every binary message is one H.264 frame: a byte that is 1 for a key frame, then the data.

use crate::hub::{Event, Hub, lock};
use crate::input::InputThread;
use crate::protocol::{HubMessage, InputMessage, MouseButton, Quality, ScreenEnd, ScreenMessage};
use crate::server::{Socket, to_message};
use crate::text_field;
use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app::AppSink;
use gstreamer_app::app_sink::AppSinkStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use x11rb::connection::Connection;
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::damage::{ConnectionExt as _, ReportLevel};
use x11rb::protocol::xfixes::{ConnectionExt as _, CursorNotifyMask};
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// Frames sent but not yet shown. More would add delay instead of smoothness.
pub const MAX_IN_TRANSIT: u32 = 3;
/// Seconds between pictures while nothing on the screen changes.
const STILL: Duration = Duration::from_secs(1);
/// Pictures after a change that are always sent. The change may have come just after a picture was
/// taken, and some decoders hold the last few back.
const AFTER_CHANGE: u32 = 4;
/// The capture always runs at a fixed rate, so a gap this long means it broke.
const FRAME_TIMEOUT: Duration = Duration::from_secs(3);

/// What changes the size and colours of a picture, the kind of memory it leaves the picture in, and
/// what encodes it. Tried in this order: the graphics chip takes a small part of the time that the
/// processor needs.
const ENCODERS: [(&str, &str, &str); 3] = [
    (
        "vapostproc",
        "video/x-raw(memory:VAMemory)",
        "vah264enc rate-control=cbr target-usage=7 b-frames=0 ref-frames=1",
    ),
    (
        "videoconvertscale n-threads=4",
        "video/x-raw",
        "vah264enc rate-control=cbr target-usage=7 b-frames=0 ref-frames=1",
    ),
    (
        "videoconvertscale n-threads=4",
        "video/x-raw",
        "x264enc tune=zerolatency speed-preset=superfast",
    ),
];

struct Settings {
    max_height: u32,
    fps: u32,
    kbps: u32,
}

fn settings(quality: Quality) -> Settings {
    let (max_height, fps, kbps) = match quality {
        Quality::Low => (720, 30, 2_000),
        Quality::Medium => (1080, 30, 6_000),
        Quality::High => (2160, 60, 12_000),
    };
    Settings {
        max_height,
        fps,
        kbps,
    }
}

/// Keeps the shape and never enlarges. H.264 needs even numbers.
fn picture_size(screen: (u32, u32), max_height: u32) -> (u32, u32) {
    let (width, height) = screen;
    let new_height = height.min(max_height);
    let new_width = width * new_height / height;
    (new_width & !1, new_height & !1)
}

struct Capture {
    pipeline: gst::Pipeline,
    frames: AppSinkStream,
    size: (u32, u32),
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Capture {
    fn start(
        display: &str,
        quality: Quality,
        (converter, memory, encoder): (&str, &str, &str),
    ) -> Result<Self> {
        gst::init()?;
        let Settings {
            max_height,
            fps,
            kbps,
        } = settings(quality);
        let (width, height) = picture_size(crate::input::screen_size(display)?, max_height);
        let key_frame_every = fps * 10;
        // The display has to be set right here, because linking the parts already opens it.
        // The leaky queue drops pictures before encoding when the device is slow, so the encoded
        // stream itself never has a gap.
        let pipeline = gst::parse::launch(&format!(
            "ximagesrc name=in display-name=\"{display}\" use-damage=false show-pointer=true \
             ! video/x-raw,framerate={fps}/1 \
             ! queue max-size-buffers=1 leaky=downstream \
             ! {converter} \
             ! {memory},format=NV12,width={width},height={height},pixel-aspect-ratio=1/1 \
             ! {encoder} bitrate={kbps} key-int-max={key_frame_every} \
             ! video/x-h264,profile=constrained-baseline \
             ! h264parse config-interval=-1 \
             ! video/x-h264,stream-format=byte-stream,alignment=au \
             ! appsink name=out sync=false max-buffers=1"
        ))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| anyhow::anyhow!("not a pipeline"))?;
        let part = |name| pipeline.by_name(name).context("missing pipeline part");
        skip_still_pictures(&part("in")?, display)?;
        let sink = part("out")?
            .downcast::<AppSink>()
            .map_err(|_| anyhow::anyhow!("not an appsink"))?;
        let capture = Self {
            frames: sink.stream(),
            pipeline,
            size: (width, height),
        };
        capture.pipeline.set_state(gst::State::Playing)?;
        Ok(capture)
    }

    /// Starts with the first encoder that really delivers a frame, and returns that frame.
    async fn start_any(display: &str, quality: Quality) -> Result<(Self, Vec<u8>)> {
        for encoder in ENCODERS {
            match Self::start(display, quality, encoder) {
                Ok(mut capture) => match capture.next_frame().await {
                    Ok(frame) => return Ok((capture, frame)),
                    Err(error) => eprintln!("{} and {}: {error:#}", encoder.0, encoder.2),
                },
                Err(error) => eprintln!("{} and {}: {error:#}", encoder.0, encoder.2),
            }
        }
        bail!("no video encoder works")
    }

    async fn next_frame(&mut self) -> Result<Vec<u8>> {
        let sample = timeout(FRAME_TIMEOUT, self.frames.next())
            .await
            .context("the capture stopped sending frames")?
            .context("the capture ended")?;
        let buffer = sample.buffer().context("empty sample")?;
        let data = buffer.map_readable()?;
        let mut frame = Vec::with_capacity(data.len() + 1);
        let is_key = !buffer.flags().contains(gst::BufferFlags::DELTA_UNIT);
        frame.push(u8::from(is_key));
        frame.extend_from_slice(&data);
        Ok(frame)
    }
}

/// Drops pictures that look like the one before. Encoding, sending and showing them would only cost
/// power and data.
fn skip_still_pictures(source: &gst::Element, display: &str) -> Result<()> {
    let changes = Mutex::new(Changes::watch(display)?);
    let sent = Mutex::new((AFTER_CHANGE, Instant::now()));
    let pad = source.static_pad("src").context("no output")?;
    pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
        // If the changes can't be followed any more, everything is sent.
        let changed = lock(&changes).any().unwrap_or(true);
        let mut state = lock(&sent);
        let (left, last) = &mut *state;
        if changed {
            *left = AFTER_CHANGE;
        }
        if *left == 0 && last.elapsed() < STILL {
            return gst::PadProbeReturn::Drop;
        }
        *left = left.saturating_sub(1);
        *last = Instant::now();
        gst::PadProbeReturn::Ok
    });
    Ok(())
}

/// Notices when the screen or the pointer changes.
struct Changes {
    x: RustConnection,
    root: u32,
    damage: u32,
    pointer: (i16, i16),
}

impl Changes {
    fn watch(display: &str) -> Result<Self> {
        let (x, screen) = x11rb::connect(Some(display))?;
        let root = x.setup().roots[screen].root;
        x.damage_query_version(1, 1)?.reply()?;
        x.xfixes_query_version(5, 0)?.reply()?;
        let damage = x.generate_id()?;
        x.damage_create(damage, root, ReportLevel::NON_EMPTY)?;
        x.xfixes_select_cursor_input(root, CursorNotifyMask::DISPLAY_CURSOR)?;
        x.flush()?;
        Ok(Self {
            x,
            root,
            damage,
            pointer: (0, 0),
        })
    }

    fn any(&mut self) -> Result<bool> {
        let place = self.x.query_pointer(self.root)?.reply()?;
        let pointer = (place.root_x, place.root_y);
        let mut changed = std::mem::replace(&mut self.pointer, pointer) != pointer;
        while let Some(event) = self.x.poll_for_event()? {
            changed = true;
            if matches!(event, XEvent::DamageNotify(_)) {
                self.x.damage_subtract(self.damage, 0u32, 0u32)?;
            }
        }
        self.x.flush()?;
        Ok(changed)
    }
}

enum Command {
    Shown,
    TextField(bool),
    SetQuality(Quality),
}

/// Runs until the device leaves or someone presses Disconnect on the laptop.
pub async fn run(socket: Socket, device_name: &str, hub: Arc<Hub>, quality: Quality) -> Result<()> {
    let mut events = hub.events();
    let _viewing = hub.count_viewer(device_name);
    let (mut writer, mut reader) = socket.split();
    let (commands, received) = mpsc::unbounded_channel();

    let (clicked, clicks) = mpsc::unbounded_channel();
    let look = text_field::after_clicks(
        clicks,
        &hub.places.input_system,
        &hub.places.display,
        |focused| drop(commands.send(Command::TextField(focused))),
    );
    let read = async {
        let input = InputThread::start(&hub.places.display)?;
        while let Some(Ok(message)) = reader.next().await {
            let Message::Text(text) = message else {
                continue;
            };
            match serde_json::from_str(&text) {
                Ok(ScreenMessage::Shown) => commands.send(Command::Shown)?,
                Ok(ScreenMessage::SetQuality { quality }) => {
                    commands.send(Command::SetQuality(quality))?;
                }
                Ok(ScreenMessage::Input(message)) => {
                    let click = InputMessage::Button {
                        button: MouseButton::Left,
                        down: false,
                    };
                    let is_click = message == click;
                    input.apply(message);
                    if is_click {
                        let _ = clicked.send(());
                    }
                }
                Err(error) => eprintln!("ignored a screen message: {error}"),
            }
        }
        anyhow::Ok(())
    };
    let disconnected = async {
        loop {
            match events.recv().await {
                Ok(Event::DisconnectViewers) => return,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => std::future::pending().await,
            }
        }
    };

    let reason = tokio::select! {
        result = read => return result,
        () = async { look.await; std::future::pending().await } => unreachable!(),
        () = disconnected => ScreenEnd::DisconnectedOnLaptop,
        error = write_frames(&mut writer, received, &hub.places.display, quality) => {
            eprintln!("the screen stopped: {error:#}");
            ScreenEnd::CaptureFailed
        }
    };
    writer
        .send(to_message(&HubMessage::ScreenEnded { reason }))
        .await?;
    writer.close().await?;
    Ok(())
}

/// Only returns when something went wrong.
async fn write_frames(
    writer: &mut (impl SinkExt<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin),
    mut commands: mpsc::UnboundedReceiver<Command>,
    display: &str,
    mut quality: Quality,
) -> anyhow::Error {
    let result: Result<()> = async {
        // A restart covers a changed screen size. A second failure in a row is a real problem.
        let mut restarted = false;
        'restart: loop {
            let (mut capture, first) = Capture::start_any(display, quality).await?;
            let (width, height) = capture.size;
            writer
                .send(to_message(&HubMessage::ScreenStarted { width, height }))
                .await?;
            writer.send(Message::binary(first)).await?;
            let mut in_transit = 1;
            loop {
                tokio::select! {
                    biased;
                    command = commands.recv() => match command.context("the device left")? {
                        Command::Shown => in_transit = u32::saturating_sub(in_transit, 1),
                        Command::TextField(focused) => {
                            writer.send(to_message(&HubMessage::TextField { focused })).await?;
                        }
                        Command::SetQuality(new) => {
                            quality = new;
                            continue 'restart;
                        }
                    },
                    frame = capture.next_frame(), if in_transit < MAX_IN_TRANSIT => match frame {
                        Ok(frame) => {
                            writer.send(Message::binary(frame)).await?;
                            in_transit += 1;
                            restarted = false;
                        }
                        Err(error) if restarted => return Err(error),
                        Err(error) => {
                            eprintln!("restarting the capture: {error:#}");
                            restarted = true;
                            continue 'restart;
                        }
                    },
                }
            }
        }
    }
    .await;
    result.expect_err("the loop only ends with an error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_keeps_its_shape_and_is_never_enlarged() {
        assert_eq!(picture_size((1920, 1080), 720), (1280, 720));
        assert_eq!(picture_size((1920, 1080), 2160), (1920, 1080));
        assert_eq!(picture_size((1366, 768), 720), (1280, 720));
        assert_eq!(picture_size((1367, 769), 2160), (1366, 768));
    }
}
