mod anim;
mod app;
mod assistant;
mod card;
mod grab;
#[path = "../ipc.rs"]
mod ipc;
mod lines;
mod markdown;
mod prefix;
mod theme;
mod transcript;
mod web;

fn main() {
    app::run(std::env::args().any(|a| a == "--show"));
}
