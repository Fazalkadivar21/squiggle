//! One dictation at a time: microphone -> tinyasr -> text -> the focused window.

use crate::app::Shared;
use crate::engine::Engine;
use crate::stitch::{Stitcher, TUNING};
use crate::{insert, pill, text};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX: Duration = Duration::from_secs(600);
/// Audio still taken after a stop in mid-word, so the last one isn't clipped.
const TAIL: Duration = Duration::from_millis(150);
/// Until a tap is released or a hold is this long, it may be a shortcut that uses the dictation key: show nothing.
const SHOW_AFTER: Duration = crate::hotkey::TAP;
/// The model leaves memory after this long unused; it loads again in ~0.2 s, while you speak.
const UNLOAD: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Idle,
    /// Recording while the key is down.
    Hold,
    HandsFree,
    Working,
}

enum Cmd {
    Start,
    Stop,
    Cancel,
}

pub struct Dictation {
    mode: Mutex<Mode>,
    tx: Mutex<Sender<Cmd>>,
    shared: OnceLock<Arc<Shared>>,
}

impl Dictation {
    pub fn new() -> Arc<Dictation> {
        let (tx, rx) = channel();
        let d = Arc::new(Dictation { mode: Mutex::new(Mode::Idle), tx: Mutex::new(tx), shared: OnceLock::new() });
        let worker = d.clone();
        std::thread::spawn(move || worker.run(rx));
        d
    }

    pub fn attach(&self, shared: Arc<Shared>) {
        let _ = self.shared.set(shared);
    }

    pub fn mode(&self) -> Mode {
        *self.mode.lock().unwrap()
    }

    /// Goes from one of `from` to `to` and tells the worker, or does nothing.
    fn go(&self, from: &[Mode], to: Mode, cmd: Option<Cmd>) -> bool {
        let mut m = self.mode.lock().unwrap();
        if self.shared.get().is_none() || !from.contains(&m) {
            return false;
        }
        *m = to;
        if let Some(c) = cmd {
            let _ = self.tx.lock().unwrap().send(c);
        }
        true
    }

    pub fn start(&self, hands_free: bool) {
        self.go(&[Mode::Idle], if hands_free { Mode::HandsFree } else { Mode::Hold }, Some(Cmd::Start));
    }

    /// From hold to hands-free.
    pub fn lock(&self) {
        if self.go(&[Mode::Hold], Mode::HandsFree, None) {
            self.shared.get().unwrap().pill.show(pill::State::HandsFree);
        }
    }

    pub fn stop(&self) {
        self.go(&[Mode::Hold, Mode::HandsFree], Mode::Working, Some(Cmd::Stop));
    }

    pub fn cancel(&self) {
        self.go(&[Mode::Hold, Mode::HandsFree], Mode::Working, Some(Cmd::Cancel));
    }

    pub fn toggle(&self) {
        if self.mode() == Mode::Idle { self.start(true) } else { self.stop() }
    }

    fn run(&self, rx: Receiver<Cmd>) {
        let mut models: Option<(String, Engine)> = None;
        loop {
            match rx.recv_timeout(UNLOAD) {
                Ok(Cmd::Start) => {}
                Ok(_) => continue, // for a dictation that had already ended by itself
                Err(RecvTimeoutError::Timeout) => {
                    models = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let sh = self.shared.get().expect("started only when attached");
            let app = insert::focused_app();
            let end = match self.session(sh, &rx, &mut models) {
                Ok(None) => pill::State::Idle,
                Ok(Some((t, ..))) if t.is_empty() => pill::State::Note("Didn't catch any speech".into()),
                Ok(Some((t, seconds, line))) => {
                    let s = sh.store.settings();
                    let release = || {
                        let wait = Instant::now();
                        while sh.modifiers_down() && wait.elapsed() < Duration::from_millis(1500) {
                            std::thread::sleep(Duration::from_millis(5)); // a held Ctrl would change the paste keys
                        }
                    };
                    sh.pill.show(pill::State::Idle);
                    let done = insert::insert(&t, &s.insert, release);
                    if s.keep_history {
                        if let Err(e) = sh.store.add(&t, seconds, &app, &line) {
                            log::error!("history: {e}");
                        }
                        sh.history_changed();
                    }
                    match done {
                        Ok(()) => pill::State::Idle,
                        Err(e) => {
                            log::error!("insert: {e}");
                            pill::State::Note("Couldn't insert — copied instead".into())
                        }
                    }
                }
                Err(e) => {
                    log::error!("{e}");
                    pill::State::Note(e)
                }
            };
            sh.pill.show(end);
            *self.mode.lock().unwrap() = Mode::Idle;
        }
    }

    /// The text and how long it was spoken, or None if cancelled. Sentences are decoded as they end, so little is left
    /// to do at the stop.
    fn session(&self, sh: &Arc<Shared>, rx: &Receiver<Cmd>, cache: &mut Option<(String, Engine)>) -> Result<Option<(String, f64, Vec<u8>)>, String> {
        let s = sh.store.settings();
        let began = Instant::now();
        // the mic first: what is said while the model loads waits in the channel
        let mut mic = Mic::open(s.mic.as_deref())?;
        let audio = mic.listen(sh.clone());

        let file = Engine::file(&sh.models_dir, &s)?;
        std::thread::scope(|scope| {
            // on screen while the model loads, which can take a second when it isn't in the disk cache
            scope.spawn(|| {
                while self.mode() == Mode::Hold && began.elapsed() < SHOW_AFTER {
                    std::thread::sleep(Duration::from_millis(5));
                }
                match self.mode() {
                    Mode::Hold => sh.pill.show(pill::State::Hold),
                    Mode::HandsFree => sh.pill.show(pill::State::HandsFree),
                    _ => return,
                }
                if s.sounds { sh.sound("pop_start.wav") }
            });
            if cache.as_ref().is_none_or(|(f, _)| f != file) {
                *cache = None; // before the next one, not beside it
                *cache = Some((file.to_string(), Engine::load(&sh.models_dir, file)?));
            }
            Ok::<(), String>(())
        })?;
        let engine = &mut cache.as_mut().unwrap().1;

        let mut decode = |pcm: &[f32]| engine.words(pcm, &s);
        let mut speech = Stitcher::new(TUNING);
        let (mut peak, mut stop) = (0f32, None::<Instant>);
        let mut heard = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(Cmd::Cancel) => return Ok(None),
                Ok(Cmd::Stop) => stop = Some(Instant::now()),
                _ => {}
            }
            if began.elapsed() >= MAX && stop.is_none() {
                self.stop(); // sends Stop
            }
            if stop.is_some_and(|t| t.elapsed() >= TAIL || speech.paused()) {
                break;
            }
            match audio.recv_timeout(Duration::from_millis(15)) {
                Ok(more) => {
                    peak = more.iter().fold(peak, |p, x| p.max(x.abs()));
                    heard.push(rms(&more));
                    speech.push(&more);
                    // what came in during the last pass first, so that the next one has it all
                    while let Ok(more) = audio.try_recv() {
                        peak = more.iter().fold(peak, |p, x| p.max(x.abs()));
                        heard.push(rms(&more));
                        speech.push(&more);
                    }
                    if stop.is_none() && speech.due() {
                        speech.step(&mut decode)?;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) if stop.is_some() => break,
                Err(RecvTimeoutError::Disconnected) => return Err("The microphone stopped".into()),
            }
        }
        drop(mic);
        while let Ok(more) = audio.recv_timeout(Duration::from_millis(100)) {
            speech.push(&more);
        }
        sh.pill.show(pill::State::Working);
        if s.sounds { sh.sound("pop_stop.wav") }
        let seconds = speech.seconds();
        let text = speech.finish(&mut decode)?;
        log::info!("{file}: {seconds:.1} s of audio, peak {:.0} dB, text {} ms after the stop", 20.0 * peak.max(1e-6).log10(), stop.map_or(0, |t| t.elapsed().as_millis()));
        if peak == 0.0 && seconds > 0.5 {
            return Err("Your microphone is muted".into());
        }
        Ok(Some((text::finish(&text, &s), seconds, line(&heard))))
    }
}

struct Mic(Child);

impl Drop for Mic {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Mic {
    fn open(source: Option<&str>) -> Result<Mic, String> {
        let mut c = Command::new("pw-record");
        c.args(["--raw", "--rate", "16000", "--channels", "1", "--format", "f32", "--latency", "20ms"]);
        if let Some(s) = source {
            c.args(["--target", s]);
        }
        c.arg("-").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map(Mic).map_err(|e| format!("pw-record: {e}"))
    }

    /// Its audio, with the level going to the pill.
    fn listen(&mut self, sh: Arc<Shared>) -> Receiver<Vec<f32>> {
        let mut out = self.0.stdout.take().expect("stdout is piped");
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let (mut buf, mut held, mut last) = ([0u8; 8192], Vec::new(), Instant::now());
            let (mut loud, mut top) = (0f32, QUIET);
            while let Ok(n @ 1..) = out.read(&mut buf) {
                held.extend_from_slice(&buf[..n]);
                let whole = held.len() / 4 * 4;
                let pcm: Vec<f32> = held[..whole].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                held.drain(..whole);
                loud = loud.max(level(rms(&pcm), &mut top));
                if last.elapsed() >= Duration::from_millis(33) {
                    sh.pill.level(loud);
                    (loud, last) = (0.0, Instant::now());
                }
                if tx.send(pcm).is_err() {
                    return;
                }
            }
        });
        rx
    }
}

fn rms(pcm: &[f32]) -> f32 {
    (pcm.iter().map(|x| x * x).sum::<f32>() / pcm.len().max(1) as f32).sqrt()
}

/// A dictation's loudness in 40 steps of 0..99, relative to its loudest.
fn line(heard: &[f32]) -> Vec<u8> {
    const STEPS: usize = 40;
    if heard.is_empty() {
        return vec![];
    }
    let step = |i: usize| i * heard.len() / STEPS;
    let loud: Vec<f32> = (0..STEPS).map(|i| heard[step(i)..step(i + 1).max(step(i) + 1)].iter().fold(0f32, |a, b| a.max(*b))).collect();
    let top = loud.iter().fold(1e-6f32, |a, b| a.max(*b));
    loud.iter().map(|x| ((x / top).sqrt() * 99.0) as u8).collect()
}

/// The loudest a barely audible mic is taken to get (dB).
const QUIET: f32 = -50.0;

/// Loudness as 0..1, relative to the loudest so far (`top`, dB): a mic turned low moves the wave as much as a hot one.
fn level(rms: f32, top: &mut f32) -> f32 {
    let db = 20.0 * rms.max(1e-6).log10();
    *top = db.max(*top - 0.02).max(QUIET);
    ((db - *top + 26.0) / 26.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        assert!(line(&[]).is_empty());
        assert_eq!(line(&[0.5]), [99; 40]);
        let l = line(&(0..400).map(|i| i as f32 / 4000.0).collect::<Vec<_>>());
        assert!(l.len() == 40 && l[39] == 99 && l[0] < 20 && l.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn the_wave_follows_any_mic() {
        for voice in [0.1, 0.005] {
            let mut top = QUIET;
            assert_eq!(level(0.0, &mut top), 0.0);
            assert!(level(voice, &mut top) > 0.95);
            assert!(level(voice / 3.0, &mut top) > 0.5);
            assert!(level(voice / 30.0, &mut top) < 0.1);
        }
    }
}
