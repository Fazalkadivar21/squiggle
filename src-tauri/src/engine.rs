//! Speech to text: Parakeet for English, tinyasr for everything else (and for English until Parakeet is there).

use crate::models;
use crate::stitch::{Word, RATE};
use crate::store::Settings;
use std::path::Path;
use transcribe_cpp::{Backend, ModelOptions, RunOptions, SessionOptions, TimestampKind};

/// More are no faster, and fight with whatever else is running.
const THREADS: usize = 4;

pub enum Engine {
    Parakeet(transcribe_cpp::Session),
    Tiny(tinyasr::Models),
}

impl Engine {
    /// The model file for these settings, among those installed.
    pub fn file(dir: &Path, s: &Settings) -> Result<&'static str, String> {
        if s.language == "en" && s.accurate && models::installed(dir, models::PARAKEET) {
            return Ok(models::PARAKEET);
        }
        models::file_for(&s.language).ok_or_else(|| format!("No model for {}", s.language))
    }

    pub fn load(dir: &Path, file: &str) -> Result<Engine, String> {
        if file != models::PARAKEET {
            return models::load(dir, file).map(Engine::Tiny);
        }
        let options = ModelOptions { backend: Backend::Cpu, ..Default::default() };
        let model = transcribe_cpp::Model::load_with(dir.join(file), &options).map_err(|e| format!("{file}: {e}"))?;
        let threads = std::thread::available_parallelism().map_or(THREADS, |n| n.get().min(THREADS));
        model.session_with(&SessionOptions { n_threads: threads as _, ..Default::default() }).map(Engine::Parakeet).map_err(|e| format!("{file}: {e}"))
    }

    /// The words of a piece of audio.
    pub fn words(&mut self, pcm: &[f32], s: &Settings) -> Result<Vec<Word>, String> {
        let vocabulary = s.words.iter().chain(s.replacements.iter().map(|r| &r.to)).map(|w| w.trim()).filter(|w| !w.is_empty());
        match self {
            Engine::Parakeet(session) => {
                let options = RunOptions { timestamps: TimestampKind::Word, vocabulary: vocabulary.map(String::from).collect(), ..Default::default() };
                let heard = session.run(pcm, &options).map_err(|e| e.to_string())?;
                let at = |ms: i64| ms.max(0) as usize * (RATE / 1000);
                Ok(heard.words.into_iter().map(|w| Word { from: at(w.t0_ms), to: at(w.t1_ms), text: w.text, join: false }).collect())
            }
            Engine::Tiny(m) => {
                let mut t = tinyasr::Transcription::new(m, &s.language, tinyasr::DEFAULT_BEAM)?;
                t.set_context_phrases(&vocabulary.collect::<Vec<_>>(), tinyasr::DEFAULT_CONTEXT_SCORE);
                t.push(pcm);
                t.finish();
                let at = |s: f32| (s.max(0.0) * RATE as f32) as usize;
                Ok(t.flatten().map(|w| Word { from: at(w.start), to: at(w.end), text: w.text, join: w.join }).collect())
            }
        }
    }
}
