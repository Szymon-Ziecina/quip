mod anim;
mod app;
mod card;
mod grab;
#[path = "../ipc.rs"]
mod ipc;
mod prefix;
mod theme;

fn main() {
    app::run(std::env::args().any(|a| a == "--show"));
}
