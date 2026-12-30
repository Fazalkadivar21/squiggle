//! The pill: a layer-shell surface at the bottom of the screen that never takes the keyboard. From Handy's overlay.

use crate::store::Store;
use gtk::prelude::{GtkWindowExt, WidgetExt};
use gtk_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

const MARGIN: i32 = 10;

#[derive(Clone, Serialize, PartialEq, Debug)]
#[serde(tag = "kind", content = "text", rename_all = "kebab-case")]
pub enum State {
    /// Off screen.
    Hidden,
    Idle,
    Hold,
    HandsFree,
    Working,
    /// Something to tell; goes away by itself.
    Note(String),
}

impl State {
    /// The window, in logical pixels: as small as the state allows, since it takes the clicks on its area.
    fn size(&self) -> (i32, i32) {
        match self {
            State::Hidden | State::Idle => (72, 22),
            State::Hold | State::Working => (100, 36),
            State::HandsFree => (144, 36),
            State::Note(_) => (280, 36),
        }
    }

    fn lasts(&self) -> Option<Duration> {
        match self {
            State::Note(_) => Some(Duration::from_millis(3500)),
            _ => None,
        }
    }
}

pub struct Pill {
    app: AppHandle,
    store: Arc<Store>,
    shown: Arc<AtomicU64>,
}

impl Pill {
    pub fn create(app: &AppHandle, store: Arc<Store>) -> tauri::Result<Pill> {
        let w = WebviewWindowBuilder::new(app, "pill", WebviewUrl::App("pill.html".into()))
            .title("Squiggle pill")
            .inner_size(72.0, 22.0)
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focusable(false)
            .focused(false)
            .visible(false)
            .build()?;
        let g = w.gtk_window()?;
        if gtk_layer_shell::is_supported() {
            g.init_layer_shell();
            g.set_namespace("squiggle-pill");
            g.set_layer(Layer::Overlay);
            g.set_keyboard_mode(KeyboardMode::None);
            g.set_exclusive_zone(0);
            g.set_anchor(Edge::Bottom, true);
            g.set_layer_shell_margin(Edge::Bottom, MARGIN);
        } else {
            log::warn!("no layer-shell: the pill is a normal window");
            g.set_focus_on_map(false);
        }
        Ok(Pill { app: app.clone(), store, shown: Arc::new(AtomicU64::new(0)) })
    }

    pub fn show(&self, state: State) {
        show(&self.app, &self.store, &self.shown, state);
    }

    pub fn level(&self, level: f32) {
        let _ = self.app.emit("level", level);
    }
}

fn show(app: &AppHandle, store: &Arc<Store>, shown: &Arc<AtomicU64>, state: State) {
    let me = shown.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app.clone();
    let to_show = if state == State::Idle && !store.settings().idle_pill { State::Hidden } else { state.clone() };
    let _ = app.run_on_main_thread(move || {
        let Some(w) = handle.get_webview_window("pill") else { return };
        let _ = handle.emit("pill", &to_show);
        if to_show == State::Hidden {
            let _ = w.hide();
            return;
        }
        if let Ok(g) = w.gtk_window() {
            // a layer surface takes its size from GTK's size request
            let (width, height) = to_show.size();
            g.set_size_request(width, height);
            g.resize(1, 1);
        }
        let _ = w.show();
    });
    if let Some(d) = state.lasts() {
        let (app, store, shown) = (app.clone(), store.clone(), shown.clone());
        std::thread::spawn(move || {
            std::thread::sleep(d);
            if shown.load(Ordering::SeqCst) == me {
                show(&app, &store, &shown, State::Idle);
            }
        });
    }
}
