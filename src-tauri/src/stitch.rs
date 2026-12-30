//! Transcribes while the speaker talks, so that nothing or little is left to do at the stop.
//!
//! Every few seconds, and at each pause, the newest audio is transcribed together with some already done before it, so
//! that no word is heard without its context. What is old enough is settled at the widest gap between words; the rest
//! is done again next time with what follows it. If the speaker had paused before the stop, the text is already there.

pub const RATE: usize = 16_000;
/// 30 ms: the step loudness is measured in.
const FRAME: usize = RATE * 30 / 1000;

/// A word and its times in samples.
pub struct Word {
    pub text: String,
    pub from: usize,
    pub to: usize,
    /// Written without a space before it.
    pub join: bool,
}

pub struct Tuning {
    /// Settled audio heard again before the new.
    pub context: usize,
    /// New audio that is transcribed without waiting for a pause.
    pub chunk: usize,
    /// How much must follow a word before it is settled.
    pub ahead: usize,
}

pub const TUNING: Tuning = Tuning { context: 3 * RATE, chunk: 5 * RATE, ahead: 3 * RATE / 2 };

pub struct Stitcher {
    t: Tuning,
    pcm: Vec<f32>,
    frames: Vec<f32>,
    /// Settled: the text of the audio up to `done`.
    text: String,
    done: usize,
    /// Not settled: the text from `done` to `covered`.
    tail: String,
    covered: usize,
}

impl Stitcher {
    pub fn new(t: Tuning) -> Stitcher {
        Stitcher { t, pcm: vec![], frames: vec![], text: String::new(), done: 0, tail: String::new(), covered: 0 }
    }

    pub fn push(&mut self, pcm: &[f32]) {
        self.pcm.extend_from_slice(pcm);
        while (self.frames.len() + 1) * FRAME <= self.pcm.len() {
            let c = &self.pcm[self.frames.len() * FRAME..][..FRAME];
            self.frames.push((c.iter().map(|x| x * x).sum::<f32>() / FRAME as f32).sqrt());
        }
    }

    pub fn seconds(&self) -> f64 {
        self.pcm.len() as f64 / RATE as f64
    }

    /// The level of the loud parts so far, and the one below which it is a pause: near the room's own noise, which on a
    /// laptop mic is far from silent.
    fn levels(&self) -> (f32, f32) {
        let mut s = self.frames.clone();
        s.sort_by(f32::total_cmp);
        let at = |part: usize| s.get(s.len() * part / 100).copied().unwrap_or(0.0);
        let top = at(95);
        (top, (at(5) * 1.8).clamp(top * 0.12, top * 0.4))
    }

    /// Whether anything was said after what is transcribed.
    fn unheard(&self, quiet: f32) -> bool {
        let new = &self.frames[(self.covered / FRAME).min(self.frames.len())..];
        new.windows(3).any(|w| w.iter().all(|&x| x > quiet)) // 90 ms: more than a click
    }

    /// Whether the last 0.24 s were quiet.
    pub fn paused(&self) -> bool {
        const PAUSE: usize = 8;
        let quiet = self.levels().1;
        self.frames.len() > PAUSE && self.frames[self.frames.len() - PAUSE..].iter().all(|&x| x <= quiet)
    }

    /// Whether to transcribe now, while recording.
    pub fn due(&self) -> bool {
        let new = self.pcm.len() - self.covered;
        if new < RATE / 2 {
            return false;
        }
        (new >= self.t.chunk || self.paused()) && self.unheard(self.levels().1)
    }

    /// Transcribes what is new. `decode` gets audio at a normal level and returns its words.
    pub fn step(&mut self, decode: &mut impl FnMut(&[f32]) -> Result<Vec<Word>, String>) -> Result<(), String> {
        let end = self.pcm.len();
        let start = self.done.saturating_sub(self.t.context);
        // brought to the level the models expect, however low the mic is turned
        let gain = (0.1 / self.levels().0.max(1e-6)).clamp(0.5, 300.0);
        let window: Vec<f32> = self.pcm[start..end].iter().map(|x| (x * gain).clamp(-1.0, 1.0)).collect();
        let mut words = decode(&window)?;
        for w in &mut words {
            w.from += start;
            w.to += start;
        }
        words.retain(|w| (w.from + w.to) / 2 >= self.done);
        // the last settled word, heard again a little later
        if let (Some(w), Some(last)) = (words.first(), self.text.split_whitespace().last()) {
            if w.from < self.done + RATE / 8 && plain(&w.text) == plain(last) {
                words.remove(0);
            }
        }
        let settle = if end - self.done >= self.t.chunk + self.t.ahead {
            let fits = |i: &usize| words[*i].from <= end - self.t.ahead && words[*i].from >= self.done + RATE;
            (1..words.len()).filter(fits).max_by_key(|&i| words[i].from.saturating_sub(words[i - 1].to)).unwrap_or(0)
        } else {
            0
        };
        if settle > 0 {
            self.done = (words[settle - 1].to + words[settle].from) / 2;
            write(&mut self.text, &words[..settle]);
        }
        self.tail.clear();
        write(&mut self.tail, &words[settle..]);
        self.covered = end;
        Ok(())
    }

    /// All of the text.
    pub fn finish(mut self, decode: &mut impl FnMut(&[f32]) -> Result<Vec<Word>, String>) -> Result<String, String> {
        if self.unheard(self.levels().1) {
            self.step(decode)?;
        }
        self.text.push_str(&self.tail);
        Ok(self.text.trim().to_string())
    }
}

fn plain(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn write(to: &mut String, words: &[Word]) {
    for w in words {
        if !w.join {
            to.push(' ');
        }
        to.extend(w.text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speech where each word is 0.4 s at its own level: level n/1000 is word n. Silence is 0.
    fn say(words: &[usize]) -> Vec<f32> {
        words.iter().flat_map(|&n| {
            let mut w = vec![0.05 + n as f32 / 1000.0; RATE * 3 / 10];
            w.extend(vec![0.0; RATE / 10]);
            w
        }).collect()
    }

    /// Hears those words, but not one cut off at the start or end of its audio.
    fn ears(gain: &std::cell::Cell<usize>) -> impl FnMut(&[f32]) -> Result<Vec<Word>, String> + '_ {
        move |pcm| {
            gain.set(gain.get() + 1);
            let (mut out, mut i) = (vec![], 0);
            while i < pcm.len() {
                let from = i;
                while i < pcm.len() && pcm[i] == pcm[from] { i += 1 }
                if pcm[from] != 0.0 && i - from == RATE * 3 / 10 {
                    out.push(Word { text: format!("{}", (pcm[from] * 1e5) as i64), from, to: i, join: false });
                }
            }
            Ok(out)
        }
    }

    #[test]
    fn nothing_lost_or_doubled() {
        for pauses in [false, true] {
            // same level throughout but for each word's own mark, so that the gain is steady
            let (mut s, calls) = (Stitcher::new(TUNING), std::cell::Cell::new(0));
            let mut hear = ears(&calls);
            let n = 80;
            for i in 0..n {
                let mut a = say(&[i % 7 + 1]);
                if pauses && i % 9 == 8 { a.extend(vec![0.0; RATE / 2]) }
                for c in a.chunks(800) {
                    s.push(c);
                    if s.due() { s.step(&mut hear).unwrap() }
                }
            }
            assert!(s.done > 20 * RATE, "settles as it goes");
            let text = s.finish(&mut hear).unwrap();
            assert_eq!(text.split(' ').count(), n);
            assert!(calls.get() < 25, "{} passes", calls.get());
        }
    }

    #[test]
    fn a_pause_before_the_stop_leaves_nothing_to_do() {
        let (mut s, calls) = (Stitcher::new(TUNING), std::cell::Cell::new(0));
        let mut hear = ears(&calls);
        let mut a = say(&[1, 2, 3, 4]);
        a.extend(vec![0.0; RATE / 2]);
        for c in a.chunks(800) {
            s.push(c);
            if s.due() { s.step(&mut hear).unwrap() }
        }
        assert_eq!(calls.get(), 1);
        assert_eq!(s.finish(&mut hear).unwrap().split(' ').count(), 4);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn silence_is_never_transcribed() {
        let mut s = Stitcher::new(TUNING);
        s.push(&vec![0.0; 10 * RATE]);
        assert!(!s.due());
        assert_eq!(s.finish(&mut |_: &[f32]| Err("asked".into())).unwrap(), "");
        assert_eq!(Stitcher::new(TUNING).finish(&mut |_: &[f32]| Err("asked".into())).unwrap(), "");
    }
}
