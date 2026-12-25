mod anim;
mod app;
mod assistant;
mod calc;
mod card;
mod commands;
mod config;
mod grab;
mod history;
#[path = "../ipc.rs"]
mod ipc;
mod laptop;
mod lines;
mod manual;
mod markdown;
mod matching;
mod prefix;
mod shell;
mod theme;
mod transcript;
mod web;

fn main() {
    // To read, or try out, what the assistant is told.
    if std::env::args().any(|a| a == "--print-prompt") {
        let _ = config::load();
        println!("{}", manual::system_prompt());
        return;
    }
    app::run(std::env::args().any(|a| a == "--show"));
}
