mod anim;
mod card;
mod daemon;
mod grab;
mod ipc;
mod prefix;
mod theme;

const HELP: &str = "quip toggle | show | hide | quit    talk to the running bar
quip daemon [--show]                start it, hidden unless --show";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("daemon") => daemon::run(args.iter().any(|a| a == "--show")),
        Some(word @ ("toggle" | "show")) => {
            if !ipc::send(word)
                && let Err(e) = ipc::start_daemon(true)
            {
                eprintln!("quip: cannot start: {e}");
                std::process::exit(1);
            }
        }
        Some(word @ ("hide" | "quit")) => {
            ipc::send(word);
        }
        _ => println!("{HELP}"),
    }
}
