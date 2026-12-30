//! Settings (a JSON file) and history (SQLite).

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// evdev code of the dictation key.
    pub hotkey: u16,
    pub language: String,
    /// English with Parakeet (large, far fewer mistakes) rather than tinyasr.
    pub accurate: bool,
    /// PipeWire source name; None: the default mic.
    pub mic: Option<String>,
    /// "paste" or "type".
    pub insert: String,
    pub sounds: bool,
    /// Keep a small tab on screen between dictations; off: nothing shows until you dictate.
    pub idle_pill: bool,
    pub remove_fillers: bool,
    pub keep_history: bool,
    pub autostart: bool,
    /// Names and jargon the recognizer should favour.
    pub words: Vec<String>,
    /// Heard -> written.
    pub replacements: Vec<Rule>,
    /// Spoken trigger -> expansion.
    pub snippets: Vec<Rule>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: evdev::KeyCode::KEY_RIGHTCTRL.code(),
            language: "en".into(),
            accurate: true,
            mic: None,
            insert: "paste".into(),
            sounds: true,
            idle_pill: false,
            remove_fillers: true,
            keep_history: true,
            autostart: false,
            words: vec![],
            replacements: vec![],
            snippets: vec![],
        }
    }
}

#[derive(Serialize)]
pub struct Entry {
    pub id: i64,
    /// Unix seconds.
    pub at: i64,
    pub text: String,
    pub words: i64,
    pub seconds: f64,
    pub app: String,
    /// How loud it was along the way, 0..99 each: what its squiggle is drawn from. Empty for old entries.
    pub line: Vec<u8>,
}

#[derive(Serialize, Default)]
pub struct Stats {
    pub words: i64,
    pub dictations: i64,
    /// Words per minute of speech.
    pub wpm: i64,
    /// Days in a row up to today (or yesterday, if nothing yet today).
    pub streak: i64,
}

pub struct Store {
    path: PathBuf,
    settings: Mutex<Settings>,
    db: Mutex<Connection>,
}

type Res<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Store {
    pub fn open(dir: &Path) -> Res<Store> {
        std::fs::create_dir_all(dir).map_err(err)?;
        let path = dir.join("settings.json");
        let settings = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                // keep what the user had, for repair by hand
                log::error!("settings.json: {e}; starting from defaults");
                let _ = std::fs::rename(&path, dir.join("settings.broken.json"));
                Settings::default()
            }),
            Err(_) => Settings::default(),
        };
        let db = Connection::open(dir.join("history.db")).map_err(err)?;
        Self::with(path, settings, db)
    }

    fn with(path: PathBuf, settings: Settings, db: Connection) -> Res<Store> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, text TEXT NOT NULL,
             words INTEGER NOT NULL, seconds REAL NOT NULL, app TEXT NOT NULL DEFAULT '');
             CREATE INDEX IF NOT EXISTS history_at ON history (at);",
        )
        .map_err(err)?;
        let has_line: bool = db.query_row("SELECT count(*) > 0 FROM pragma_table_info('history') WHERE name = 'line'", [], |r| r.get(0)).map_err(err)?;
        if !has_line {
            db.execute_batch("ALTER TABLE history ADD COLUMN line BLOB NOT NULL DEFAULT x''").map_err(err)?;
        }
        Ok(Store { path, settings: Mutex::new(settings), db: Mutex::new(db) })
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn save(&self, s: Settings) -> Res<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&s).map_err(err)?).map_err(err)?;
        std::fs::rename(&tmp, &self.path).map_err(err)?;
        *self.settings.lock().unwrap() = s;
        Ok(())
    }

    pub fn add(&self, text: &str, seconds: f64, app: &str, line: &[u8]) -> Res<()> {
        let words = text.split_whitespace().count() as i64;
        self.db.lock().unwrap()
            .execute(
                "INSERT INTO history (at, text, words, seconds, app, line) VALUES (unixepoch(), ?1, ?2, ?3, ?4, ?5)",
                params![text, words, seconds, app, line],
            )
            .map(|_| ())
            .map_err(err)
    }

    /// Newest first, older than `before` (an id) if given.
    pub fn list(&self, query: &str, before: Option<i64>, limit: i64) -> Res<Vec<Entry>> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT id, at, text, words, seconds, app, line FROM history
                 WHERE id < ?1 AND instr(lower(text), lower(?2)) > 0 ORDER BY id DESC LIMIT ?3",
            )
            .map_err(err)?;
        let rows = q
            .query_map(params![before.unwrap_or(i64::MAX), query, limit], |r| {
                Ok(Entry { id: r.get(0)?, at: r.get(1)?, text: r.get(2)?, words: r.get(3)?, seconds: r.get(4)?, app: r.get(5)?, line: r.get(6)? })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn delete(&self, id: Option<i64>) -> Res<()> {
        let db = self.db.lock().unwrap();
        match id {
            Some(id) => db.execute("DELETE FROM history WHERE id = ?1", [id]),
            None => db.execute("DELETE FROM history", []),
        }
        .map(|_| ())
        .map_err(err)
    }

    pub fn stats(&self) -> Res<Stats> {
        let db = self.db.lock().unwrap();
        let (words, dictations, seconds): (i64, i64, f64) = db
            .query_row("SELECT coalesce(sum(words), 0), count(*), coalesce(sum(seconds), 0.0) FROM history", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(err)?;
        // how many days ago each active day was, newest first
        let mut q = db
            .prepare(
                "SELECT DISTINCT CAST(julianday('now', 'localtime', 'start of day')
                 - julianday(at, 'unixepoch', 'localtime', 'start of day') AS INTEGER) AS ago FROM history ORDER BY ago",
            )
            .map_err(err)?;
        let days: Vec<i64> = q.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        let wpm = if seconds > 1.0 { (words as f64 * 60.0 / seconds).round() as i64 } else { 0 };
        Ok(Stats { words, dictations, wpm, streak: streak(&days) })
    }
}

fn streak(ago: &[i64]) -> i64 {
    match ago.first() {
        Some(&first) if first <= 1 => ago.iter().enumerate().take_while(|&(i, &d)| d == first + i as i64).count() as i64,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaks() {
        assert_eq!(streak(&[]), 0);
        assert_eq!(streak(&[0, 1, 2, 4]), 3);
        assert_eq!(streak(&[1, 2]), 2);
        assert_eq!(streak(&[2, 3]), 0);
    }

    #[test]
    fn history_pages_searches_and_counts() {
        let s = Store::with("/dev/null".into(), Settings::default(), Connection::open_in_memory().unwrap()).unwrap();
        for t in ["one two three", "Four five", "100% six_seven"] {
            s.add(t, 1.0, "kitty", &[1, 99]).unwrap();
        }
        let texts = |q: &str, b| s.list(q, b, 2).unwrap().into_iter().map(|e| e.text).collect::<Vec<_>>();
        assert_eq!(texts("", None), ["100% six_seven", "Four five"]);
        assert_eq!(texts("", Some(2)), ["one two three"]);
        assert_eq!(texts("fouR", None), ["Four five"]);
        assert_eq!(texts("%", None), ["100% six_seven"]); // not a wildcard
        assert_eq!(s.list("", None, 1).unwrap()[0].line, [1, 99]);
        let st = s.stats().unwrap();
        assert_eq!((st.words, st.dictations, st.wpm, st.streak), (7, 3, 140, 1));
        s.delete(Some(1)).unwrap();
        assert_eq!(s.stats().unwrap().dictations, 2);
        s.delete(None).unwrap();
        assert_eq!(s.stats().unwrap().words, 0);
    }

    #[test]
    fn older_settings_files_still_load() {
        let s: Settings = serde_json::from_str(r#"{"language":"ur"}"#).unwrap();
        assert_eq!(s, Settings { language: "ur".into(), ..Settings::default() });
    }
}
