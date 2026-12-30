//! The Tauri app: windows, commands, command line.

use crate::dictation::Dictation;
use crate::hotkey::{self, Hotkey};
use crate::models::{self, Language};
use crate::pill::{Pill, State as PillState};
use crate::store::{Entry, Settings, Stats, Store};
use crate::insert;
use serde::Serialize;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// What the threads outside Tauri need.
pub struct Shared {
    app: AppHandle,
    pub store: Arc<Store>,
    pub pill: Pill,
    pub models_dir: PathBuf,
    sounds: PathBuf,
    hotkey: OnceLock<Arc<Hotkey>>,
    dictation: Arc<Dictation>,
}

impl Shared {
    pub fn history_changed(&self) {
        let _ = self.app.emit_to("main", "history", ());
    }

    pub fn modifiers_down(&self) -> bool {
        self.hotkey.get().is_some_and(|h| h.modifiers_down())
    }

    pub fn sound(&self, name: &str) {
        let child = Command::new("pw-play").args(["--volume", "0.5"]).arg(self.sounds.join(name)).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        if let Ok(mut c) = child {
            std::thread::spawn(move || c.wait());
        }
    }
}

type Res<T> = Result<T, String>;
type App<'a> = State<'a, Arc<Shared>>;

#[derive(Serialize)]
struct Mic {
    id: String,
    name: String,
}

#[derive(Serialize)]
struct Boot {
    settings: Settings,
    languages: &'static [Language],
    installed: Vec<&'static str>,
    mics: Vec<Mic>,
    /// The accurate English model, if it isn't installed yet.
    accurate_missing: Option<&'static str>,
    /// False: no keyboard can be read, so only the pill and the command line start a dictation.
    hotkey_works: bool,
}

fn mics() -> Vec<Mic> {
    let out = Command::new("pactl").args(["-f", "json", "list", "sources"]).stderr(Stdio::null()).output();
    let list = out.ok().and_then(|o| serde_json::from_slice::<Vec<serde_json::Value>>(&o.stdout).ok()).unwrap_or_default();
    let text = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    list.iter()
        .map(|v| Mic { id: text(v, "name"), name: text(v, "description") })
        .filter(|m| !m.id.is_empty() && !m.id.ends_with(".monitor"))
        .collect()
}

#[tauri::command(async)]
fn boot(app: App) -> Boot {
    let mut installed: Vec<&str> = models::languages().iter().map(|l| l.file.as_str()).filter(|f| models::installed(&app.models_dir, f)).collect();
    installed.dedup();
    Boot {
        settings: app.store.settings(),
        languages: models::languages(),
        installed,
        accurate_missing: (!models::installed(&app.models_dir, models::PARAKEET)).then_some(models::PARAKEET),
        mics: mics(),
        hotkey_works: app.hotkey.get().is_some_and(|h| h.works()),
    }
}

#[tauri::command(async)]
fn save(app: App, settings: Settings) -> Res<()> {
    let old = app.store.settings();
    if !hotkey::usable(settings.hotkey) {
        return Err("That key types something; pick a modifier or a function key".into());
    }
    if models::file_for(&settings.language).is_none() {
        return Err("Unknown language".into());
    }
    if settings.autostart != old.autostart {
        autostart(settings.autostart)?;
    }
    if let Some(h) = app.hotkey.get() {
        h.set(settings.hotkey);
    }
    let pill = settings.idle_pill != old.idle_pill;
    app.store.save(settings)?;
    if pill && app.dictation.mode() == crate::dictation::Mode::Idle {
        app.pill.show(PillState::Idle);
    }
    Ok(())
}

/// A systemd user service tied to the graphical session. Plain autostart entries don't run under a bare Hyprland.
fn autostart(on: bool) -> Res<()> {
    let systemctl = |args: &[&str]| match Command::new("systemctl").arg("--user").args(args).output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("systemctl: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => Err(format!("systemctl: {e}")),
    };
    if !on {
        return systemctl(&["disable", "squiggle.service"]);
    }
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
    let dir = config.ok_or("no home directory")?.join("systemd/user");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let unit = format!(
        "[Unit]\nDescription=Squiggle dictation\nPartOf=graphical-session.target\nAfter=graphical-session.target\n\n\
         [Service]\nExecStart=\"{}\" --background\n\n[Install]\nWantedBy=graphical-session.target\n",
        exe.display()
    );
    std::fs::write(dir.join("squiggle.service"), unit).map_err(|e| e.to_string())?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "squiggle.service"])
}

#[tauri::command(async)]
fn capture_hotkey(app: App) -> Option<u16> {
    app.hotkey.get().and_then(|h| h.capture())
}

#[tauri::command(async)]
fn download(app: App, file: String) -> Res<()> {
    if file != models::PARAKEET && !models::languages().iter().any(|l| l.file == file) {
        return Err("Unknown model".into());
    }
    models::download(&app.models_dir, &file, |p| {
        let _ = app.app.emit_to("main", "download", p);
    })
}

#[tauri::command(async)]
fn history(app: App, query: String, before: Option<i64>) -> Res<Vec<Entry>> {
    app.store.list(query.trim(), before, 60)
}

#[tauri::command(async)]
fn stats(app: App) -> Res<Stats> {
    app.store.stats()
}

#[tauri::command(async)]
fn delete(app: App, id: Option<i64>) -> Res<()> {
    app.store.delete(id)
}

#[tauri::command(async)]
fn copy(text: String) -> Res<()> {
    insert::copy(&text, &[])
}

/// For pasting into Squiggle's own fields, which WebKitGTK doesn't do under every compositor.
#[tauri::command(async)]
fn clipboard() -> String {
    insert::clipboard()
}

#[tauri::command(async)]
fn dictate(app: App, action: &str) {
    command(&app.dictation, action);
}

fn command(d: &Dictation, action: &str) -> bool {
    match action {
        "start" => d.start(false),
        "stop" => d.stop(),
        "toggle" => d.toggle(),
        "cancel" => d.cancel(),
        _ => return false,
    }
    true
}

fn open_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let w = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Squiggle")
        .inner_size(980.0, 680.0)
        .min_inner_size(640.0, 460.0)
        .decorations(false)
        .build();
    if let Err(e) = w {
        log::error!("main window: {e}");
    }
}

/// `squiggle`: opens the window. `squiggle --toggle | --start | --stop | --cancel`: for compositor keybinds.
/// `squiggle --background`: only the pill.
fn arguments(app: &AppHandle, args: &[String]) {
    let known = args.iter().skip(1).find_map(|a| a.strip_prefix("--"));
    let shared = app.state::<Arc<Shared>>();
    match known {
        Some("background") => {}
        Some(a) if command(&shared.dictation, a) => {}
        _ => open_main(app),
    }
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| arguments(app, &args)))
        .setup(|app| {
            let handle = app.handle().clone();
            let dir = app.path().app_data_dir()?;
            let store = Arc::new(Store::open(&dir)?);
            // sounds are written out rather than looked up, so that the binary is all there is to install
            let sounds = dir.join("sounds");
            std::fs::create_dir_all(&sounds)?;
            std::fs::write(sounds.join("pop_start.wav"), include_bytes!("../resources/pop_start.wav"))?;
            std::fs::write(sounds.join("pop_stop.wav"), include_bytes!("../resources/pop_stop.wav"))?;
            let dictation = Dictation::new();
            let shared = Arc::new(Shared {
                pill: Pill::create(&handle, store.clone())?,
                app: handle.clone(),
                models_dir: dir.join("models"),
                sounds,
                hotkey: OnceLock::new(),
                dictation: dictation.clone(),
                store,
            });
            dictation.attach(shared.clone());
            let _ = shared.hotkey.set(Hotkey::start(shared.store.settings().hotkey, dictation));
            app.manage(shared.clone());
            shared.pill.show(PillState::Idle);
            arguments(&handle, &std::env::args().collect::<Vec<_>>());
            Ok(())
        })
        .on_window_event(|w, e| {
            if let (WindowEvent::CloseRequested { api, .. }, "pill") = (e, w.label()) {
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![boot, save, capture_hotkey, download, history, stats, delete, copy, clipboard, dictate, quit])
        .build(tauri::generate_context!())
        .expect("Tauri starts");
    app.run(|_, _| {});
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}
