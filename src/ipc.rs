#![allow(dead_code)] // each of the two programs uses its own half
//! The small socket between `quip toggle` and the daemon. No GTK in here.
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| "/tmp".into())
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join("quip.sock")
}

/// Returns false when no daemon is listening.
pub fn send(word: &str) -> bool {
    UnixStream::connect(socket_path()).is_ok_and(|mut s| s.write_all(word.as_bytes()).is_ok())
}

/// Start the daemon on its own, so it outlives whoever pressed the key.
pub fn start_daemon(show: bool) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    // It is installed right beside this program.
    let mut c = Command::new(std::env::current_exe()?.with_file_name("quip-daemon"));
    c.current_dir("/").process_group(0);
    if show {
        c.arg("--show");
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
}
