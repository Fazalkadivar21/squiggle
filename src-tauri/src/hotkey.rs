//! The dictation key, read straight from the keyboards (evdev): Wayland has no global shortcuts with press and release
//! of a lone modifier. Needs read access to /dev/input (the `input` group). Only the dictation key, Escape and
//! which modifiers are down are looked at; no other key is stored or logged.
//!
//! Tap: hands-free, until the next press. Hold: dictate until release. Escape: cancel.

use crate::dictation::{Dictation, Mode};
use evdev::{Device, EventSummary, KeyCode};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A shorter press is a tap.
const TAP: Duration = Duration::from_millis(300);
/// Another key this soon after a modifier: a normal shortcut (Ctrl+C), not dictation.
const CHORD: Duration = Duration::from_millis(600);

const MODIFIERS: [KeyCode; 8] = [
    KeyCode::KEY_LEFTCTRL, KeyCode::KEY_RIGHTCTRL, KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_RIGHTSHIFT,
    KeyCode::KEY_LEFTALT, KeyCode::KEY_RIGHTALT, KeyCode::KEY_LEFTMETA, KeyCode::KEY_RIGHTMETA,
];

/// Keys that type nothing, so holding one is harmless.
pub fn usable(code: u16) -> bool {
    let k = KeyCode::new(code);
    MODIFIERS.contains(&k)
        || (KeyCode::KEY_F1.code()..=KeyCode::KEY_F10.code()).contains(&code)
        || [KeyCode::KEY_F11, KeyCode::KEY_F12, KeyCode::KEY_INSERT, KeyCode::KEY_PAUSE, KeyCode::KEY_SCROLLLOCK, KeyCode::KEY_COMPOSE].contains(&k)
        || (KeyCode::KEY_F13.code()..=KeyCode::KEY_F24.code()).contains(&code)
}

type Capture = Mutex<Option<Sender<Option<u16>>>>;

pub struct Hotkey {
    code: AtomicU16,
    /// A bit per entry of MODIFIERS.
    down: AtomicU32,
    capture: Capture,
    keyboards: Mutex<HashSet<PathBuf>>,
}

struct Key {
    code: u16,
    down: bool,
}

impl Hotkey {
    pub fn start(code: u16, dictation: Arc<Dictation>) -> Arc<Hotkey> {
        let h = Arc::new(Hotkey { code: AtomicU16::new(code), down: AtomicU32::new(0), capture: Mutex::new(None), keyboards: Mutex::default() });
        let (tx, rx) = channel();
        let hub = h.clone();
        std::thread::spawn(move || loop {
            hub.open_new(&tx);
            std::thread::sleep(Duration::from_secs(3)); // plugged in later, or back from sleep
        });
        let hub = h.clone();
        std::thread::spawn(move || hub.run(rx, &dictation));
        h
    }

    pub fn set(&self, code: u16) {
        self.code.store(code, Ordering::Relaxed);
    }

    /// Whether any keyboard can be read.
    pub fn works(&self) -> bool {
        !self.keyboards.lock().unwrap().is_empty()
    }

    pub fn modifiers_down(&self) -> bool {
        self.down.load(Ordering::Relaxed) != 0
    }

    /// The next usable key pressed; None on Escape or after 10 s.
    pub fn capture(&self) -> Option<u16> {
        let (tx, rx) = channel();
        *self.capture.lock().unwrap() = Some(tx);
        let code = rx.recv_timeout(Duration::from_secs(10)).ok().flatten();
        *self.capture.lock().unwrap() = None;
        code
    }

    fn open_new(self: &Arc<Self>, tx: &Sender<Key>) {
        let Ok(dir) = std::fs::read_dir("/dev/input") else { return };
        for path in dir.flatten().map(|e| e.path()) {
            if !path.to_string_lossy().contains("/event") || self.keyboards.lock().unwrap().contains(&path) {
                continue;
            }
            let Ok(mut dev) = Device::open(&path) else { continue };
            if !dev.supported_keys().is_some_and(|k| k.contains(KeyCode::KEY_A) || k.contains(KeyCode::KEY_RIGHTCTRL)) {
                continue;
            }
            self.keyboards.lock().unwrap().insert(path.clone());
            log::info!("listening on {} ({})", path.display(), dev.name().unwrap_or("?"));
            let (hub, tx) = (self.clone(), tx.clone());
            std::thread::spawn(move || {
                while let Ok(events) = dev.fetch_events() {
                    for e in events {
                        if let EventSummary::Key(_, code, v @ (0 | 1)) = e.destructure() {
                            if tx.send(Key { code: code.code(), down: v == 1 }).is_err() {
                                return;
                            }
                        }
                    }
                }
                hub.keyboards.lock().unwrap().remove(&path); // unplugged
                hub.down.store(0, Ordering::Relaxed);
            });
        }
    }

    fn run(&self, rx: Receiver<Key>, d: &Dictation) {
        let mut fsm = Fsm::default();
        while let Ok(k) = rx.recv() {
            if let Some(i) = MODIFIERS.iter().position(|m| m.code() == k.code) {
                if k.down { self.down.fetch_or(1 << i, Ordering::Relaxed) } else { self.down.fetch_and(!(1 << i), Ordering::Relaxed) };
            }
            if k.down {
                let mut waiting = self.capture.lock().unwrap();
                let esc = k.code == KeyCode::KEY_ESC.code();
                if waiting.is_some() && (esc || usable(k.code)) {
                    let _ = waiting.take().unwrap().send((!esc).then_some(k.code));
                    fsm.press = Press::Ignored;
                    continue;
                }
            }
            match fsm.step(k.code, k.down, self.code.load(Ordering::Relaxed), d.mode(), Instant::now()) {
                Some(Do::Start) => d.start(false),
                Some(Do::HandsFree) => d.lock(),
                Some(Do::Stop) => d.stop(),
                Some(Do::Cancel) => d.cancel(),
                None => {}
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Do {
    Start,
    HandsFree,
    Stop,
    Cancel,
}

#[derive(Default, Clone, Copy)]
enum Press {
    #[default]
    None,
    Held(Instant),
    /// Down, but its release means nothing.
    Ignored,
}

#[derive(Default)]
struct Fsm {
    press: Press,
}

impl Fsm {
    fn step(&mut self, code: u16, down: bool, hotkey: u16, mode: Mode, now: Instant) -> Option<Do> {
        let live = matches!(mode, Mode::Hold | Mode::HandsFree);
        if code == hotkey {
            return match (down, self.press, mode) {
                (true, _, Mode::Idle) => { self.press = Press::Held(now); Some(Do::Start) }
                (true, _, Mode::HandsFree) => { self.press = Press::Ignored; Some(Do::Stop) }
                (true, ..) => { self.press = Press::Ignored; None }
                (false, Press::Held(t), _) if now - t < TAP => { self.press = Press::None; Some(Do::HandsFree) }
                (false, Press::Held(_), _) => { self.press = Press::None; Some(Do::Stop) }
                (false, Press::Ignored, _) => { self.press = Press::None; None }
                (false, ..) => None,
            };
        }
        if !down || !live {
            return None;
        }
        let chord = match self.press {
            Press::Held(t) => now - t < CHORD && MODIFIERS.iter().any(|m| m.code() == hotkey),
            _ => false,
        };
        if chord || code == KeyCode::KEY_ESC.code() {
            self.press = if matches!(self.press, Press::Held(_)) { Press::Ignored } else { Press::None };
            return Some(Do::Cancel);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: u16 = 97;
    const C: u16 = 46;

    /// Plays (ms, code, down) events, with the mode following the actions.
    fn play(events: &[(u64, u16, bool)]) -> Vec<Do> {
        let (mut f, mut mode, t0, mut out) = (Fsm::default(), Mode::Idle, Instant::now(), vec![]);
        for &(ms, code, down) in events {
            if let Some(a) = f.step(code, down, K, mode, t0 + Duration::from_millis(ms)) {
                mode = match a { Do::Start => Mode::Hold, Do::HandsFree => Mode::HandsFree, _ => Mode::Idle };
                out.push(a);
            }
        }
        out
    }

    #[test]
    fn gestures() {
        // hold
        assert_eq!(play(&[(0, K, true), (900, K, false)]), [Do::Start, Do::Stop]);
        // tap to start, tap to finish, and again
        assert_eq!(play(&[(0, K, true), (100, K, false), (5000, K, true), (5100, K, false), (6000, K, true), (6100, K, false)]), [Do::Start, Do::HandsFree, Do::Stop, Do::Start, Do::HandsFree]);
        // Ctrl+C
        assert_eq!(play(&[(0, K, true), (200, C, true), (260, C, false), (280, K, false)]), [Do::Start, Do::Cancel]);
        // a key brushed while talking
        assert_eq!(play(&[(0, K, true), (2000, C, true), (3000, K, false)]), [Do::Start, Do::Stop]);
        assert_eq!(play(&[(0, K, true), (2000, 1, true), (3000, K, false)]), [Do::Start, Do::Cancel]);
        // hands-free: typing goes on, Escape cancels
        assert_eq!(play(&[(0, K, true), (100, K, false), (900, C, true), (1500, 1, true)]), [Do::Start, Do::HandsFree, Do::Cancel]);
        assert_eq!(play(&[(0, C, true), (10, 1, true)]), []);
    }

    #[test]
    fn keys_that_type_are_refused() {
        assert!(usable(97) && usable(KeyCode::KEY_F9.code()) && usable(KeyCode::KEY_F12.code()));
        assert!(!usable(C) && !usable(KeyCode::KEY_SPACE.code()) && !usable(KeyCode::KEY_ENTER.code()) && !usable(1));
    }
}
