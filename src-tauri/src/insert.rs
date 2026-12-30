//! Puts text into the focused window (Wayland).

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Time for the window to ask for the clipboard before the old one comes back.
const SETTLE: Duration = Duration::from_millis(400);

/// `release` returns once no modifier key is held; it is called when all else is ready.
pub fn insert(text: &str, method: &str, release: impl Fn()) -> Result<(), String> {
    // so that the next dictation follows on; not after a line break
    let text = if text.ends_with(char::is_whitespace) { text.to_string() } else { format!("{text} ") };
    // typed, a line break would be Enter, which sends the message in most chats
    let done = if method == "type" && !text.contains('\n') {
        release();
        run("wtype", &["--", &text])
    } else {
        paste(&text, release)
    };
    if done.is_err() {
        copy(text.trim_end(), &[])?;
    }
    done
}

/// Whether a window class is a terminal: there Ctrl+V is a control character, while elsewhere it is the one paste key
/// that always works (Firefox and its forks ignore Shift+Insert on Wayland).
fn is_terminal(class: &str) -> bool {
    const NAMES: [&str; 16] = [
        "kitty", "foot", "alacritty", "wezterm", "ghostty", "konsole", "terminal", "terminator", "tilix", "xterm", "urxvt", "st-256color", "ptyxis",
        "kgx", "org.gnome.console", "yakuake",
    ];
    let class = class.to_lowercase();
    NAMES.iter().any(|n| class.contains(n))
}

/// Both clipboards: Shift+Insert pastes the primary one in terminals.
fn paste(text: &str, release: impl Fn()) -> Result<(), String> {
    let began = std::time::Instant::now();
    let (old, terminal) = std::thread::scope(|s| {
        let (primary, app) = (s.spawn(|| Saved::take(&["--primary"])), s.spawn(|| is_terminal(&focused_app())));
        let clipboard = Saved::take(&[]);
        ((clipboard, primary.join().unwrap_or(Saved::Empty)), app.join().unwrap_or(false))
    });
    copy(text, &["--sensitive"])?; // clipboard managers skip it
    if terminal {
        copy(text, &["--sensitive", "--primary"])?;
    }
    release();
    let keys = if terminal {
        run("wtype", &["-M", "shift", "-k", "Insert", "-m", "shift"])
    } else {
        run("wtype", &["-M", "ctrl", "-k", "v", "-m", "ctrl"])
    };
    log::info!("pasted in {} ms", began.elapsed().as_millis());
    if keys.is_ok() {
        std::thread::sleep(SETTLE);
        old.0.restore(&[]);
        if terminal {
            old.1.restore(&["--primary"]);
        }
    }
    keys
}

pub fn copy(text: &str, args: &[&str]) -> Result<(), String> {
    feed(text.as_bytes(), &[args, &["--type", "text/plain;charset=utf-8"]].concat())
}

/// The clipboard's text, if it has any.
pub fn clipboard() -> String {
    let out = Command::new("wl-paste").args(["--no-newline", "--type", "text"]).stderr(Stdio::null()).output();
    out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn feed(data: &[u8], args: &[&str]) -> Result<(), String> {
    let mut c = Command::new("wl-copy").args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("wl-copy: {e}"))?;
    c.stdin.take().unwrap().write_all(data).map_err(|e| format!("wl-copy: {e}"))?;
    match c.wait() {
        Ok(s) if s.success() => Ok(()),
        s => Err(format!("wl-copy: {s:?}")),
    }
}

/// What a clipboard held: its text, else its image.
enum Saved {
    Empty,
    Data(String, Vec<u8>),
}

impl Saved {
    fn take(which: &[&str]) -> Saved {
        let get = |args: &[&str]| Command::new("wl-paste").args(which).args(args).stderr(Stdio::null()).output().ok().filter(|o| o.status.success()).map(|o| o.stdout);
        let types = get(&["--list-types"]).map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
        let best = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "image/png", "image/jpeg", "text/uri-list"].into_iter().find(|t| types.lines().any(|l| l == *t));
        match best.and_then(|t| Some((t, get(&["--no-newline", "--type", t])?))) {
            Some((t, data)) => Saved::Data(t.into(), data),
            None => Saved::Empty,
        }
    }

    fn restore(self, which: &[&str]) {
        let r = match self {
            Saved::Data(t, data) => feed(&data, &[which, &["--type", &t]].concat()),
            Saved::Empty => run("wl-copy", &[which, &["--clear"]].concat()),
        };
        if let Err(e) = r {
            log::warn!("restoring the clipboard: {e}");
        }
    }
}

fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    match Command::new(cmd).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{cmd}: {s}")),
        Err(e) => Err(format!("{cmd}: {e}")),
    }
}

/// The focused window's class, for the history; empty outside Hyprland.
pub fn focused_app() -> String {
    let out = Command::new("hyprctl").args(["activewindow", "-j"]).stderr(Stdio::null()).output();
    out.ok()
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
        .and_then(|v| Some(v.get("class")?.as_str()?.to_string()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::is_terminal;

    #[test]
    fn terminals() {
        for t in ["kitty", "foot", "footclient", "com.mitchellh.ghostty", "org.wezfurlong.wezterm", "org.gnome.Terminal", "Alacritty"] {
            assert!(is_terminal(t), "{t}");
        }
        for t in ["zen", "firefox", "code", "com.t3tools.T3Code", "org.gnome.TextEditor", ""] {
            assert!(!is_terminal(t), "{t}");
        }
    }
}
