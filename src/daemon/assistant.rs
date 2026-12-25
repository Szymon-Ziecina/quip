//! One `claude` process per conversation. It has no tools and doesn't know the user's settings or projects.
use crate::lines;
use gtk4::glib::{self, ControlFlow};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;

/// Which model, and whether it may search the web. It never gets any other tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kind {
    pub model: &'static str,
    pub web: bool,
}

pub const NORMAL: Kind = Kind { model: "haiku", web: false };
pub const WEB: Kind = Kind { model: "haiku", web: true };
pub const DEEP: Kind = Kind { model: "sonnet", web: false };

const PROMPT: &str = include_str!("../../assistant/system-prompt.txt");

#[derive(Debug, PartialEq)]
pub enum Event {
    Text(String),
    /// It went off to search. What it said so far was only small talk.
    Searching,
    Done,
    /// Something went wrong. One plain line for the person.
    Failed(String),
}

struct Running {
    child: Child,
    input: UnixStream,
    source: Option<glib::SourceId>,
}

pub struct Assistant {
    pub kind: Kind,
    running: RefCell<Option<Running>>,
    busy: Cell<bool>,
    on_event: Box<dyn Fn(Event)>,
}

impl Assistant {
    pub fn new(kind: Kind, on_event: impl Fn(Event) + 'static) -> Rc<Self> {
        Rc::new(Self { kind, running: RefCell::default(), busy: Cell::new(false), on_event: Box::new(on_event) })
    }

    pub fn is_busy(&self) -> bool {
        self.busy.get()
    }

    /// Start the process ahead of the first question: that saves most of a second.
    pub fn prepare(self: &Rc<Self>) -> std::io::Result<()> {
        if self.running.borrow().is_some() {
            return Ok(());
        }
        let (output, theirs) = UnixStream::pair()?;
        let (input, stdin) = UnixStream::pair()?;
        let local = glib::home_dir().join(".local/bin/claude");
        let mut c = Command::new(if local.exists() { local.as_os_str() } else { "claude".as_ref() });
        c.args(["-p", "--model", self.kind.model, "--system-prompt", PROMPT, "--setting-sources", "", "--strict-mcp-config"])
            .args(["--tools", if self.kind.web { "WebSearch" } else { "" }, "--disable-slash-commands", "--no-session-persistence"])
            .args(["--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
            .arg("--include-partial-messages")
            .current_dir("/")
            .stdin(Stdio::from(OwnedFd::from(stdin)))
            .stdout(Stdio::from(OwnedFd::from(theirs)))
            .stderr(Stdio::null());
        if self.kind.web {
            c.args(["--allowedTools", "WebSearch"]);
        }
        for (key, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("CLAUDE")) {
            c.env_remove(key);
        }
        let child = c.spawn()?;
        let me = Rc::downgrade(self);
        let source = lines::follow(output, move |line| {
            let Some(me) = me.upgrade() else { return ControlFlow::Break };
            match line {
                Some(line) => {
                    if let Some(event) = understand(line) {
                        me.pass_on(event);
                    }
                }
                None => {
                    if let Some(mut r) = me.running.take() {
                        r.source = None;
                        let _ = r.child.wait();
                    }
                    me.pass_on(Event::Failed("The assistant stopped unexpectedly. Ask again to restart it.".into()));
                }
            }
            ControlFlow::Continue
        });
        self.running.replace(Some(Running { child, input, source }));
        Ok(())
    }

    fn pass_on(&self, event: Event) {
        if !self.busy.get() {
            return; // the tail of something already stopped
        }
        if !matches!(event, Event::Text(_) | Event::Searching) {
            self.busy.set(false);
        }
        (self.on_event)(event);
    }

    fn send(&self, message: Value) -> bool {
        self.running
            .borrow_mut()
            .as_mut()
            .is_some_and(|r| r.input.write_all(format!("{message}\n").as_bytes()).is_ok())
    }

    pub fn ask(self: &Rc<Self>, question: &str) {
        let started = self.prepare();
        self.busy.set(true);
        let message = json!({"type": "user", "message": {"role": "user", "content": question}});
        if started.is_err() {
            self.pass_on(Event::Failed("Can't start Claude Code. Check that `claude` works in a terminal.".into()));
        } else if !self.send(message) {
            self.end();
            self.pass_on(Event::Failed("The assistant had stopped. Ask again to restart it.".into()));
        }
    }

    /// Stop the answer but keep the conversation. The process still reports the end, as an error, which `understand`
    /// turns into Done.
    pub fn stop(&self) {
        self.send(json!({"type": "control_request", "request_id": "stop", "request": {"subtype": "interrupt"}}));
    }

    /// Forget the conversation.
    pub fn end(&self) {
        if let Some(mut r) = self.running.take() {
            if let Some(source) = r.source.take() {
                source.remove();
            }
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
    }

    pub fn reset(&self) {
        self.busy.set(false);
        self.end();
    }
}

impl Drop for Assistant {
    fn drop(&mut self) {
        self.end();
    }
}

fn understand(line: &str) -> Option<Event> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "stream_event" => {
            if v["event"]["content_block"]["type"] == "tool_use" {
                return Some(Event::Searching);
            }
            let delta = &v["event"]["delta"];
            (delta["type"] == "text_delta").then(|| Event::Text(delta["text"].as_str().unwrap_or("").into()))
        }
        "result" if v["is_error"] == true => {
            if v["subtype"] == "error_during_execution" {
                return Some(Event::Done);
            }
            Some(Event::Failed(explain(v["result"].as_str().unwrap_or(""))))
        }
        "result" => Some(Event::Done),
        _ => None,
    }
}

fn explain(error: &str) -> String {
    let e = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
    if has(&["login", "api key", "authenticat", "oauth"]) {
        "Not logged in. Run `claude` in a terminal and log in.".into()
    } else if has(&["limit"]) {
        format!("Claude's limit is reached. {}", error.lines().next().unwrap_or(""))
    } else if has(&["connect", "network", "fetch", "enotfound", "timed out", "timeout"]) {
        "No connection. Check the Wi-Fi and ask again.".into()
    } else {
        format!("Something went wrong: {}", error.lines().next().unwrap_or("no details"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_the_stream() {
        let text = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}}"#;
        assert_eq!(understand(text), Some(Event::Text("Hi".into())));
        let thinking = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hm"}}}"#;
        assert_eq!(understand(thinking), None);
        assert_eq!(understand(r#"{"type":"result","is_error":false,"result":"Hi"}"#), Some(Event::Done));
        assert_eq!(understand(r#"{"type":"result","is_error":true,"subtype":"error_during_execution"}"#), Some(Event::Done));
        assert_eq!(understand("not json"), None);
    }

    #[test]
    fn explains_errors() {
        assert!(explain("Invalid API key · Please run /login").starts_with("Not logged in"));
        assert!(explain("API Error: Unable to connect to API (ENOTFOUND)").starts_with("No connection"));
        assert!(explain("You've hit your limit · resets 3am").contains("resets 3am"));
    }
}
