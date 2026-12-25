mod anim;
mod app;
mod assistant;
mod calc;
mod card;
mod commands;
mod grab;
mod history;
#[path = "../ipc.rs"]
mod ipc;
mod laptop;
mod lines;
mod markdown;
mod matching;
mod prefix;
mod shell;
mod theme;
mod transcript;
mod web;

fn main() {
    app::run(std::env::args().any(|a| a == "--show"));
}
