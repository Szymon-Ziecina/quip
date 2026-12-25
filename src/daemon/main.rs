//! The daemon: owns the window and talks to the assistant.

mod animation;
mod api;
mod api_key;
mod app;
mod assistant;
mod calc;
mod card;
mod commands;
mod config;
mod focus_grab;
mod fuzzy;
mod help;
mod history;
mod hotkey;
#[path = "../ipc.rs"]
mod ipc;
mod line_reader;
mod markdown;
mod mode;
mod shell;
mod system;
mod theme;
mod transcript;
mod web;

fn main() {
    // Lets developers inspect the generated system prompt.
    if std::env::args().any(|a| a == "--print-prompt") {
        let _ = config::load();
        println!("{}", help::system_prompt());
        return;
    }
    app::run(std::env::args().any(|a| a == "--show"));
}
