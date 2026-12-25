//! `$`: run what the person typed, with fish or else the login shell, in the home folder. Nothing else ever gets here.
use crate::lines;
use gtk4::glib::{self, ControlFlow};
use std::cell::RefCell;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

const LONGEST: Duration = Duration::from_secs(30);
/// More output than this isn't for a pop-up.
const MOST: usize = 40_000;

pub enum Event {
    Output(String),
    /// How it ended, if there is something to say about it.
    End(Option<String>),
}

pub struct Shell {
    child: RefCell<Child>,
    reader: RefCell<Option<glib::SourceId>>,
    limit: RefCell<Option<glib::SourceId>>,
    on_event: Box<dyn Fn(Event)>,
}

/// Without colour codes and the like.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.next() {
                Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                Some(']') => while chars.next().is_some_and(|c| c != '\u{7}' && c != '\u{1b}') {},
                _ => {}
            }
        } else if c == '\t' || !c.is_control() {
            out.push(c);
        }
    }
    out
}

fn program() -> std::ffi::OsString {
    match glib::find_program_in_path("fish") {
        Some(fish) => fish.into(),
        None => std::env::var_os("SHELL").unwrap_or_else(|| "sh".into()),
    }
}

impl Shell {
    pub fn run(command: &str, on_event: impl Fn(Event) + 'static) -> std::io::Result<Rc<Self>> {
        let (ours, theirs) = UnixStream::pair()?;
        let child = Command::new(program())
            .args(["-c", command])
            .current_dir(glib::home_dir())
            .env("TERM", "dumb")
            .env("NO_COLOR", "1")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(theirs.try_clone()?)))
            .stderr(Stdio::from(OwnedFd::from(theirs)))
            .spawn()?;
        let me = Rc::new(Self {
            child: RefCell::new(child),
            reader: RefCell::default(),
            limit: RefCell::default(),
            on_event: Box::new(on_event),
        });
        let mut size = 0;
        let reader = lines::follow(
            ours,
            glib::clone!(#[weak] me, #[upgrade_or] ControlFlow::Break, move |line| {
                let Some(line) = line else {
                    // No more output, but it may still be busy.
                    let wait = glib::clone!(#[weak] me, #[upgrade_or] ControlFlow::Break, move || {
                        let Ok(Some(status)) = me.child.borrow_mut().try_wait() else { return ControlFlow::Continue };
                        me.reader.take();
                        me.end(status.code().filter(|c| *c != 0).map(|c| format!("exit {c}")));
                        ControlFlow::Break
                    });
                    me.reader.replace(Some(glib::timeout_add_local(Duration::from_millis(10), wait)));
                    return ControlFlow::Break;
                };
                size += line.len() + 1;
                if size > MOST {
                    me.reader.take();
                    me.kill();
                    me.end(Some("stopped, too much output".into()));
                    return ControlFlow::Break;
                }
                (me.on_event)(Event::Output(plain(line) + "\n"));
                ControlFlow::Continue
            }),
        );
        me.reader.replace(reader);
        let limit = glib::clone!(#[weak] me, move || {
            me.limit.take();
            me.stop("stopped after 30 s");
        });
        me.limit.replace(Some(glib::timeout_add_local_once(LONGEST, limit)));
        Ok(me)
    }

    pub fn stop(&self, why: &str) {
        if let Some(id) = self.reader.take() {
            id.remove();
        }
        self.kill();
        self.end(Some(why.into()));
    }

    /// The command and everything it started.
    fn kill(&self) {
        let group = format!("-{}", self.child.borrow().id());
        let _ = Command::new("kill").args(["-KILL", "--", &group]).stderr(Stdio::null()).status();
        let _ = self.child.borrow_mut().wait();
    }

    fn end(&self, why: Option<String>) {
        if let Some(id) = self.limit.take() {
            id.remove();
        }
        (self.on_event)(Event::End(why));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn strips_escape_codes() {
        assert_eq!(super::plain("\u{1b}[1;31mred\u{1b}[0m \u{1b}]0;title\u{7}ok\r"), "red ok");
    }
}
