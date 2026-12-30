fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,squiggle=info")).init();
    webkit_renderer::apply();
    app::run();
}

mod app;
mod dictation;
mod engine;
mod hotkey;
mod insert;
mod models;
mod pill;
mod stitch;
mod store;
mod text;
mod webkit_renderer;
