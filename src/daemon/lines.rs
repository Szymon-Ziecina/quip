//! Read lines from a socket on the main loop, without a thread.
use gtk4::glib::{self, ControlFlow};
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

/// `each` gets every line, then None once at the end. The caller must forget the source when it returns Break or
/// has been given None, because it is already gone by then.
pub fn follow(stream: UnixStream, mut each: impl FnMut(Option<&str>) -> ControlFlow + 'static) -> Option<glib::SourceId> {
    stream.set_nonblocking(true).ok()?;
    let fd = stream.as_raw_fd();
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    let when = glib::IOCondition::IN | glib::IOCondition::HUP;
    Some(glib_unix::unix_fd_add_local(fd, when, move |_, _| {
        loop {
            match reader.read_until(b'\n', &mut line) {
                Ok(_) if line.ends_with(b"\n") => {
                    let flow = each(Some(String::from_utf8_lossy(&line).trim_end()));
                    line.clear();
                    if flow == ControlFlow::Break {
                        return flow;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return ControlFlow::Continue,
                _ => {
                    each(None);
                    return ControlFlow::Break;
                }
            }
        }
    }))
}
