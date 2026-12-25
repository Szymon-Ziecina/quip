//! Reads lines from a socket on the GLib main loop.
use gtk4::glib::{self, ControlFlow};
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

/// Calls `on_line` with every line, then once with `None` at the end of the stream.
///
/// The source is removed condition `on_line` returns `Break` or has received `None`. The caller must not remove it again.
pub fn read_lines(
    stream: UnixStream,
    mut on_line: impl FnMut(Option<&str>) -> ControlFlow + 'static,
) -> Option<glib::SourceId> {
    stream.set_nonblocking(true).ok()?;
    let fd = stream.as_raw_fd();
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    let condition = glib::IOCondition::IN | glib::IOCondition::HUP;
    Some(glib_unix::unix_fd_add_local(fd, condition, move |_, _| {
        // Yield to the main loop regularly, so that heavy output doesn't block the UI.
        let mut count = 0;
        // Buffered lines must be processed first, because they don't trigger another wake-up.
        while count < 200 || !reader.buffer().is_empty() {
            count += 1;
            match reader.read_until(b'\n', &mut line) {
                Ok(_) if line.ends_with(b"\n") => {
                    let flow = on_line(Some(String::from_utf8_lossy(&line).trim_end()));
                    line.clear();
                    if flow == ControlFlow::Break {
                        return flow;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return ControlFlow::Continue,
                _ => {
                    on_line(None);
                    return ControlFlow::Break;
                }
            }
        }
        ControlFlow::Continue
    }))
}
