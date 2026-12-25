//! Command-line client that controls the daemon.
//!
//! It is a separate binary so that a key press doesn't pay for loading GTK.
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
