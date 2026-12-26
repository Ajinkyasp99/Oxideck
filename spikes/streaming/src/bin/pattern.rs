//! Test picture: a machine-readable clock, a click counter, text and motion. Prints the input it receives.
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use x11rb::connection::Connection;
use x11rb::protocol::{Event, xproto::*};
use x11rb::wrapper::ConnectionExt as _;

const B: u16 = 32;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (c, n) = x11rb::connect(None)?;
    let s = c.setup().roots[n].clone();
    let (w, h) = (s.width_in_pixels, s.height_in_pixels);
    let win = c.generate_id()?;
    let mask = EventMask::BUTTON_PRESS | EventMask::KEY_PRESS;
    let aux = CreateWindowAux::new().override_redirect(1).event_mask(mask);
    c.create_window(0, win, s.root, 0, 0, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &aux)?;
    c.map_window(win)?;
    c.sync()?;
    c.set_input_focus(InputFocus::PARENT, win, x11rb::CURRENT_TIME)?;
    let pm = c.generate_id()?;
    c.create_pixmap(s.root_depth, pm, s.root, w, h)?;
    let (white, black, text) = (c.generate_id()?, c.generate_id()?, c.generate_id()?);
    let font = c.generate_id()?;
    c.open_font(font, b"fixed")?;
    c.create_gc(white, pm, &CreateGCAux::new().foreground(0xffffff))?;
    c.create_gc(black, pm, &CreateGCAux::new().foreground(0))?;
    c.create_gc(text, pm, &CreateGCAux::new().foreground(0xd0d0d0).background(0x1e1e1e).font(font))?;
    let bg = c.generate_id()?;
    c.create_gc(bg, pm, &CreateGCAux::new().foreground(0x1e1e1e))?;
    let map = c.get_keyboard_mapping(8, 248)?.reply()?;
    let per = map.keysyms_per_keycode as usize;
    let mut clicks = 0u8;
    let mut typed = String::new();
    let mut tick = 0i32;
    let mut since = std::time::Instant::now();
    loop {
        while let Some(e) = c.poll_for_event()? {
            match e {
                Event::ButtonPress(e) => {
                    clicks = clicks.wrapping_add(1);
                    println!("click {} at {},{}", e.detail, e.event_x, e.event_y);
                }
                Event::KeyPress(e) => {
                    let shifted = u16::from(e.state) & 1 == 1;
                    let sym = map.keysyms[(e.detail as usize - 8) * per + shifted as usize];
                    if let Some(ch) = char::from_u32(sym).filter(|_| sym < 256) {
                        typed.push(ch);
                        println!("typed so far: {typed}");
                    }
                }
                _ => {}
            }
        }
        let all = Rectangle { x: 0, y: 0, width: w, height: h };
        c.poly_fill_rectangle(pm, bg, &[all])?;
        for i in 0..60 {
            let line = format!("{i:3}  fn stream_{i}(o: &Opts) -> Result<(), Error> {{ let il1 = O0 + {}; }}  // rn m iIl| {{}}[]();:", i * 37);
            c.image_text8(pm, text, 40, 150 + i * 15, line.as_bytes())?;
        }
        let t = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u32;
        let (mut on, mut offs) = (vec![], vec![]);
        let mut put = |x: i16, y: i16, v: bool| {
            let r = Rectangle { x: x * B as i16, y: y * B as i16, width: B, height: B };
            if v { on.push(r) } else { offs.push(r) }
        };
        for i in 0..32 {
            let v = t >> (31 - i) & 1 == 1;
            put(i, 0, v);
            put(i, 1, !v);
        }
        for i in 0..8 {
            let v = clicks >> (7 - i) & 1 == 1;
            put(i, 2, v);
            put(i + 8, 2, !v);
        }
        tick += 8;
        if tick % 4000 == 0 {
            println!("pattern fps={:.0}", 500.0 / since.elapsed().as_secs_f64());
            since = std::time::Instant::now();
        }
        on.push(Rectangle { x: 1100 + (tick % 700) as i16, y: 300, width: 100, height: 400 });
        c.poly_fill_rectangle(pm, white, &on)?;
        c.poly_fill_rectangle(pm, black, &offs)?;
        c.copy_area(pm, win, white, 0, 0, 0, 0, w, h)?;
        c.sync()?;
        std::thread::sleep(Duration::from_millis(8));
    }
}
