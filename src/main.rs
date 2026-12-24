//! What the key runs. Kept apart from the daemon because loading GTK alone takes 35 ms, and this needs 1.
mod ipc;

const HELP: &str = "quip toggle | show | hide | quit    talk to the running bar
quip daemon                         start it, hidden";

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let started = match arg.as_str() {
        "daemon" => ipc::start_daemon(false),
        word @ ("toggle" | "show") if !ipc::send(word) => ipc::start_daemon(true),
        "toggle" | "show" => Ok(()),
        word @ ("hide" | "quit") => {
            ipc::send(word);
            Ok(())
        }
        _ => {
            println!("{HELP}");
            Ok(())
        }
    };
    if let Err(e) = started {
        eprintln!("quip: cannot start quip-daemon: {e}");
        std::process::exit(1);
    }
}
