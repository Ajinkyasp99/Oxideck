//! Throwaway test: X11 screen -> H.264 -> WebSocket, with input coming back.
use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tungstenite::{Message, WebSocket, protocol::Role};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::protocol::xtest::ConnectionExt as _;

struct Opts {
    display: String,
    port: u16,
    encoder: String,
    fps: u32,
    kbps: u32,
    /// Frames sent but not yet shown by the client. Keeps delay from piling up in TCP buffers.
    in_flight: u32,
    allow_input: bool,
    token: String,
}

fn opts() -> Opts {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str, d: &str| {
        a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned().unwrap_or(d.into())
    };
    let mut raw = [0u8; 12];
    std::fs::File::open("/dev/urandom").unwrap().read_exact(&mut raw).unwrap();
    let random: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    Opts {
        display: get("--display", ":99"),
        port: get("--port", "47800").parse().unwrap(),
        encoder: get("--encoder", "va"),
        fps: get("--fps", "60").parse().unwrap(),
        kbps: get("--kbps", "8000").parse().unwrap(),
        in_flight: get("--in-flight", "3").parse().unwrap(),
        allow_input: a.iter().any(|x| x == "--allow-input"),
        token: get("--token", &random),
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

fn cpu_ticks() -> u64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap();
    let f: Vec<&str> = s.rsplit(')').next().unwrap().split_whitespace().collect();
    f[11].parse::<u64>().unwrap() + f[12].parse::<u64>().unwrap()
}

fn pipeline(o: &Opts) -> (gst::Pipeline, gst_app::AppSink) {
    let gop = o.fps * 10;
    let k = o.kbps;
    let enc = match o.encoder.as_str() {
        "va" => format!("vah264enc rate-control=cbr bitrate={k} target-usage=7 b-frames=0 ref-frames=1 key-int-max={gop}"),
        "nv" => format!("nvh264enc zerolatency=true rc-mode=cbr bitrate={k} gop-size={gop}"),
        "x264" => format!("x264enc tune=zerolatency speed-preset=superfast bitrate={k} key-int-max={gop}"),
        e => panic!("unknown encoder {e}"),
    };
    // The leaky queue drops raw frames when the client falls behind, so the encoded stream never breaks.
    let p = gst::parse::launch(&format!(
        "ximagesrc display-name={} use-damage=false show-pointer=true ! video/x-raw,framerate={}/1 \
         ! queue max-size-buffers=1 leaky=downstream ! videoconvert n-threads=4 ! video/x-raw,format=NV12 \
         ! {enc} ! video/x-h264,profile=constrained-baseline ! h264parse config-interval=-1 ! video/x-h264,stream-format=byte-stream,alignment=au \
         ! appsink name=out sync=false max-buffers=1",
        o.display, o.fps
    ))
    .unwrap()
    .downcast::<gst::Pipeline>()
    .unwrap();
    let sink = p.by_name("out").unwrap().downcast().unwrap();
    (p, sink)
}

struct Input {
    conn: x11rb::rust_connection::RustConnection,
    root: u32,
    keys: HashMap<u32, (u8, bool)>,
    shift: u8,
}

impl Input {
    fn new(display: &str) -> Self {
        let (conn, n) = x11rb::connect(Some(display)).unwrap();
        let root = conn.setup().roots[n].root;
        let (lo, hi) = (conn.setup().min_keycode, conn.setup().max_keycode);
        let map = conn.get_keyboard_mapping(lo, hi - lo + 1).unwrap().reply().unwrap();
        let per = map.keysyms_per_keycode as usize;
        let mut keys = HashMap::new();
        for (i, syms) in map.keysyms.chunks(per).enumerate() {
            for (level, s) in syms.iter().take(2).enumerate() {
                if *s != 0 {
                    keys.entry(*s).or_insert((lo + i as u8, level == 1));
                }
            }
        }
        let shift = keys[&0xffe1].0;
        Self { conn, root, keys, shift }
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        self.conn.xtest_fake_input(kind, detail, 0, self.root, x, y, 0).unwrap();
    }

    fn key(&self, sym: u32) {
        let Some(&(code, shifted)) = self.keys.get(&sym) else {
            println!("input: no key for {sym:#x}");
            return;
        };
        if shifted {
            self.fake(2, self.shift, 0, 0);
        }
        self.fake(2, code, 0, 0);
        self.fake(3, code, 0, 0);
        if shifted {
            self.fake(3, self.shift, 0, 0);
        }
    }

    fn apply(&self, msg: &str) {
        let (cmd, rest) = msg.split_once(' ').unwrap_or((msg, ""));
        match cmd {
            "m" => {
                let v: Vec<i16> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
                if let [x, y] = v[..] {
                    self.fake(6, 0, x, y);
                }
            }
            "d" => self.fake(4, rest.parse().unwrap_or(1), 0, 0),
            "u" => self.fake(5, rest.parse().unwrap_or(1), 0, 0),
            "t" => rest.chars().for_each(|c| self.key(if c == '\n' { 0xff0d } else { c as u32 })),
            "k" => self.key(rest.parse().unwrap_or(0)),
            _ => {}
        }
        self.conn.flush().unwrap();
    }
}

fn stream(o: &Opts, tcp: TcpStream) {
    tcp.set_nodelay(true).unwrap();
    let ws = tungstenite::accept(tcp.try_clone().unwrap()).unwrap();
    drop(ws);
    let writer = Arc::new(Mutex::new(WebSocket::from_raw_socket(tcp.try_clone().unwrap(), Role::Server, None)));
    let mut reader = WebSocket::from_raw_socket(tcp, Role::Server, None);
    let acked = Arc::new(AtomicU32::new(0));
    let open = Arc::new(AtomicBool::new(true));

    let (p, sink) = pipeline(o);
    p.set_state(gst::State::Playing).unwrap();
    println!("client connected, encoder={} {}fps {}kbps", o.encoder, o.fps, o.kbps);

    std::thread::scope(|s| {
        let (w, a, op) = (writer.clone(), acked.clone(), open.clone());
        s.spawn(move || {
            let input = o.allow_input.then(|| Input::new(&o.display));
            while let Ok(m) = reader.read() {
                let Message::Text(t) = m else { continue };
                match t.split_once(' ') {
                    Some(("a", n)) => a.store(n.parse().unwrap_or(0), SeqCst),
                    Some(("p", t0)) => {
                        let _ = w.lock().unwrap().send(Message::text(format!("P {t0} {}", now_ms())));
                    }
                    Some(("s", j)) => println!("client {j}"),
                    _ => {
                        if let Some(i) = &input {
                            i.apply(&t)
                        }
                    }
                }
            }
            op.store(false, SeqCst);
        });

        let (mut seq, mut frames, mut bytes) = (0u32, 0u32, 0usize);
        let (mut since, mut cpu) = (Instant::now(), cpu_ticks());
        while open.load(SeqCst) {
            let Some(sample) = sink.try_pull_sample(gst::ClockTime::from_mseconds(500)) else {
                if let Some(m) = p.bus().unwrap().pop_filtered(&[gst::MessageType::Error]) {
                    println!("pipeline error: {m:?}");
                    break;
                }
                continue;
            };
            let buf = sample.buffer().unwrap();
            seq += 1;
            let map = buf.map_readable().unwrap();
            let mut out = Vec::with_capacity(map.len() + 5);
            out.push(!buf.flags().contains(gst::BufferFlags::DELTA_UNIT) as u8);
            out.extend(seq.to_be_bytes());
            out.extend_from_slice(&map);
            frames += 1;
            bytes += out.len();
            if writer.lock().unwrap().send(Message::binary(out)).is_err() {
                break;
            }
            while open.load(SeqCst) && seq.saturating_sub(acked.load(SeqCst)) >= o.in_flight {
                std::thread::sleep(Duration::from_micros(500));
            }
            let dt = since.elapsed().as_secs_f64();
            if dt >= 5.0 {
                println!(
                    "server fps={:.0} kbps={:.0} cpu={:.0}% of one core",
                    frames as f64 / dt,
                    bytes as f64 * 8.0 / 1000.0 / dt,
                    (cpu_ticks() - cpu) as f64 / dt
                );
                (frames, bytes, since, cpu) = (0, 0, Instant::now(), cpu_ticks());
            }
        }
        open.store(false, SeqCst);
        let _ = writer.lock().unwrap().get_ref().shutdown(std::net::Shutdown::Both);
    });
    p.set_state(gst::State::Null).unwrap();
    println!("client disconnected");
}

fn main() {
    gst::init().unwrap();
    let o = opts();
    let real = std::env::var("DISPLAY").unwrap_or_default();
    if o.allow_input && o.display == real {
        println!("WARNING: input goes to your real desktop {real}");
    }
    let l = TcpListener::bind(("127.0.0.1", o.port)).unwrap();
    println!("http://localhost:{}/{} input={}", o.port, o.token, o.allow_input);
    for tcp in l.incoming() {
        let mut tcp = tcp.unwrap();
        let mut b = [0u8; 4096];
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let Ok(n) = tcp.peek(&mut b) else { continue };
        tcp.set_read_timeout(None).unwrap();
        let req = String::from_utf8_lossy(&b[..n]).to_string();
        let path = req.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
        if path == format!("/{}/ws", o.token) {
            stream(&o, tcp); // one client at a time is enough for the test
        } else {
            let _ = tcp.read(&mut b);
            let (code, body) = if path == format!("/{}", o.token) {
                ("200 OK", include_str!("client.html"))
            } else {
                ("404 Not Found", "not found")
            };
            let _ = write!(
                tcp,
                "HTTP/1.1 {code}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    }
}
