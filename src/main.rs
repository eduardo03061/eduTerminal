#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod providers;
mod session;
mod ui;

fn main() {
    let dir = config::app_dir();
    let _ = std::fs::create_dir_all(&dir);
    let log_dir = dir.clone();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::write(log_dir.join("panic.log"), format!("{info}\n"));
        eprintln!("{info}");
    }));
    if let Err(err) = app::run() {
        eprintln!("{err}");
    }
}
