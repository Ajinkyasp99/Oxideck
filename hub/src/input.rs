//! Mouse and keyboard input on the laptop, through the X server's test extension.

use crate::hub::lock;
use crate::monitors::Area;
use crate::protocol::{InputMessage, MouseButton};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT, KeyButMask, MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Programs need a moment to notice that a key now means another character.
const REMAP_PAUSE: Duration = Duration::from_millis(30);
/// Wheel steps accepted in one message.
const MAX_SCROLL: i32 = 50;

const RETURN: u32 = 0xff0d;
const TAB: u32 = 0xff09;
const SHIFT: u32 = 0xffe1;

/// Applies input in order on its own thread. Lets go of everything when dropped.
pub struct InputThread(mpsc::Sender<InputMessage>);

impl InputThread {
    /// Pointer positions are inside `shown`. Without a picture they mean nothing and are ignored.
    pub fn start(display: &str, shown: Arc<Mutex<Option<Area>>>) -> Result<Self> {
        let mut input = Input::connect(display, shown)?;
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            for message in messages {
                if let Err(error) = input.apply(message) {
                    eprintln!("input failed: {error:#}");
                }
            }
        });
        Ok(Self(sender))
    }

    pub fn apply(&self, message: InputMessage) {
        // Fails only if the thread is gone, which it already reported.
        let _ = self.0.send(message);
    }
}

struct Input {
    x: RustConnection,
    root: u32,
    shown: Arc<Mutex<Option<Area>>>,
    /// Key code for each symbol, and whether it needs Shift.
    keys: HashMap<u32, (u8, bool)>,
    symbols_per_key: u8,
    /// A key with no meaning of its own, for characters the keyboard doesn't have.
    spare: Option<u8>,
    held: HashSet<u8>,
}

impl Input {
    fn connect(display: &str, shown: Arc<Mutex<Option<Area>>>) -> Result<Self> {
        let (x, screen) = x11rb::connect(Some(display))?;
        let root = x.setup().roots[screen].root;
        let (first, last) = (x.setup().min_keycode, x.setup().max_keycode);
        let map = x.get_keyboard_mapping(first, last - first + 1)?.reply()?;
        let mut keys = HashMap::new();
        let mut spare = None;
        for (code, symbols) in
            (first..=last).zip(map.keysyms.chunks(map.keysyms_per_keycode.into()))
        {
            if symbols.iter().all(|symbol| *symbol == 0) {
                spare = Some(code);
            }
            for (symbol, shifted) in symbols.iter().zip([false, true]) {
                if *symbol != 0 {
                    keys.entry(*symbol).or_insert((code, shifted));
                }
            }
        }
        Ok(Self {
            symbols_per_key: map.keysyms_per_keycode,
            x,
            root,
            shown,
            keys,
            spare,
            held: HashSet::new(),
        })
    }

    fn fake(&self, event: u8, detail: u8, x: i16, y: i16) -> Result<()> {
        self.x
            .xtest_fake_input(event, detail, 0, self.root, x, y, 0)?;
        Ok(())
    }

    fn apply(&mut self, message: InputMessage) -> Result<()> {
        match message {
            InputMessage::MoveTo { x, y } => {
                let Some(shown) = *lock(&self.shown) else {
                    return Ok(());
                };
                let at = |part: f32, start: i16, size: u16| {
                    start + (part.clamp(0.0, 1.0) * f32::from(size - 1)).round() as i16
                };
                self.fake(
                    MOTION_NOTIFY_EVENT,
                    0,
                    at(x, shown.x, shown.width),
                    at(y, shown.y, shown.height),
                )?;
            }
            InputMessage::Button { button, down } => {
                let button = match button {
                    MouseButton::Left => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Right => 3,
                };
                if down {
                    self.held.insert(button);
                    self.fake(BUTTON_PRESS_EVENT, button, 0, 0)?;
                } else if self.held.remove(&button) {
                    self.fake(BUTTON_RELEASE_EVENT, button, 0, 0)?;
                }
            }
            InputMessage::Scroll { x, y } => {
                for (steps, back, forward) in [(y, 4, 5), (x, 6, 7)] {
                    let button = if steps < 0 { back } else { forward };
                    for _ in 0..steps.saturating_abs().min(MAX_SCROLL) {
                        self.fake(BUTTON_PRESS_EVENT, button, 0, 0)?;
                        self.fake(BUTTON_RELEASE_EVENT, button, 0, 0)?;
                    }
                }
            }
            InputMessage::Text { text } => {
                for character in text.chars() {
                    self.type_character(character)?;
                }
            }
            InputMessage::Keys { keys } => self.press_together(&keys)?,
        }
        self.x.flush()?;
        Ok(())
    }

    fn type_character(&mut self, character: char) -> Result<()> {
        let symbol = symbol_of(character);
        let Some(&(code, mut shifted)) = self.keys.get(&symbol) else {
            return self.type_with_spare_key(symbol);
        };
        // Caps Lock turns letters around, so Shift has to do the opposite.
        if character.is_alphabetic() {
            let pointer = self.x.query_pointer(self.root)?.reply()?;
            shifted ^= pointer.mask.contains(KeyButMask::LOCK);
        }
        let shift = self.code_of(SHIFT)?;
        if shifted {
            self.fake(KEY_PRESS_EVENT, shift, 0, 0)?;
        }
        self.fake(KEY_PRESS_EVENT, code, 0, 0)?;
        self.fake(KEY_RELEASE_EVENT, code, 0, 0)?;
        if shifted {
            self.fake(KEY_RELEASE_EVENT, shift, 0, 0)?;
        }
        Ok(())
    }

    fn type_with_spare_key(&self, symbol: u32) -> Result<()> {
        let code = self.spare.context("the keyboard has no unused key")?;
        self.set_symbol(code, symbol)?;
        thread::sleep(REMAP_PAUSE);
        self.fake(KEY_PRESS_EVENT, code, 0, 0)?;
        self.fake(KEY_RELEASE_EVENT, code, 0, 0)?;
        self.x.sync()?;
        // The program looks the key up when it handles the event, so don't clear it at once.
        thread::sleep(REMAP_PAUSE);
        Ok(())
    }

    fn set_symbol(&self, code: u8, symbol: u32) -> Result<()> {
        let symbols = vec![symbol; self.symbols_per_key.into()];
        self.x
            .change_keyboard_mapping(1, code, self.symbols_per_key, &symbols)?;
        self.x.sync()?;
        Ok(())
    }

    fn code_of(&self, symbol: u32) -> Result<u8> {
        let (code, _) = self
            .keys
            .get(&symbol)
            .with_context(|| format!("the keyboard has no key {symbol:#x}"))?;
        Ok(*code)
    }

    fn press_together(&self, names: &[String]) -> Result<()> {
        let codes = names
            .iter()
            .map(|name| {
                let symbol = key_named(name).with_context(|| format!("unknown key {name:?}"))?;
                self.code_of(symbol)
            })
            .collect::<Result<Vec<_>>>()?;
        for code in &codes {
            self.fake(KEY_PRESS_EVENT, *code, 0, 0)?;
        }
        for code in codes.iter().rev() {
            self.fake(KEY_RELEASE_EVENT, *code, 0, 0)?;
        }
        Ok(())
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        for button in &self.held {
            let _ = self.fake(BUTTON_RELEASE_EVENT, *button, 0, 0);
        }
        if let Some(code) = self.spare {
            let _ = self.set_symbol(code, 0);
        }
        let _ = self.x.sync();
    }
}

fn symbol_of(character: char) -> u32 {
    match character {
        '\n' => RETURN,
        '\t' => TAB,
        // Latin-1 characters are their own symbol. The rest have a fixed offset.
        ' '..='~' | '\u{a0}'..='\u{ff}' => character.into(),
        _ => 0x0100_0000 + u32::from(character),
    }
}

fn key_named(name: &str) -> Option<u32> {
    let mut characters = name.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        return Some(symbol_of(character.to_ascii_lowercase()));
    }
    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=12).contains(&number).then(|| 0xffbd + number);
    }
    Some(match name {
        "enter" => RETURN,
        "tab" => TAB,
        "backspace" => 0xff08,
        "escape" => 0xff1b,
        "delete" => 0xffff,
        "home" => 0xff50,
        "left" => 0xff51,
        "up" => 0xff52,
        "right" => 0xff53,
        "down" => 0xff54,
        "page_up" => 0xff55,
        "page_down" => 0xff56,
        "end" => 0xff57,
        "shift" => SHIFT,
        "ctrl" => 0xffe3,
        "alt" => 0xffe9,
        "super" => 0xffeb,
        "space" => ' '.into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_match_x_symbols() {
        for (name, symbol) in [
            ("a", Some(0x61)),
            ("C", Some(0x63)),
            ("f1", Some(0xffbe)),
            ("f12", Some(0xffc9)),
            ("f13", None),
            ("enter", Some(0xff0d)),
            ("nope", None),
            ("", None),
        ] {
            assert_eq!(key_named(name), symbol, "{name}");
        }
    }

    #[test]
    fn characters_outside_latin_1_use_unicode_symbols() {
        assert_eq!(symbol_of('é'), 0xe9);
        assert_eq!(symbol_of('₹'), 0x0100_20b9);
    }
}
