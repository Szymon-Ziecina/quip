//! Runs Claude Code as a subprocess, one per conversation.
//!
//! The process gets no tools (except web search for [`Profile::Web`]) and ignores the user's Claude Code settings.
use crate::{config, help, line_reader};
use gtk4::glib::{self, ControlFlow};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Determines the model and tools of a process.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Profile {
    Normal,
    Web,
    Deep,
}

impl Profile {
    pub fn model(self) -> String {
        let c = config::get();
        if self == Self::Deep { c.deep_model.clone() } else { c.model.clone() }
    }
}

/// A request fails after this long without any output.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq)]
pub enum Event {
    Text(String),
    /// A web search has started. Text received so far should be discarded.
    Searching,
    Done,
    /// The request failed, with a message for the user.
    Failed(String),
}

struct Process {
    child: Child,
    input: UnixStream,
    source: Option<glib::SourceId>,
}

pub struct Assistant {
    pub profile: Profile,
    process: RefCell<Option<Process>>,
    busy: Cell<bool>,
    /// Identifies the current process, so that late output of a previous one is ignored.
    generation: Cell<u32>,
    last_activity: Cell<Instant>,
    on_event: Box<dyn Fn(Event)>,
}

impl Assistant {
    pub fn new(profile: Profile, on_event: impl Fn(Event) + 'static) -> Rc<Self> {
        Rc::new(Self {
            profile,
            process: RefCell::default(),
            busy: Cell::new(false),
            generation: Cell::new(0),
            last_activity: Cell::new(Instant::now()),
            on_event: Box::new(on_event),
        })
    }

    pub fn is_busy(&self) -> bool {
        self.busy.get()
    }

    pub fn is_running(&self) -> bool {
        self.process.borrow().is_some()
    }

    /// Starts the process if it isn't running. Doing this before the first question reduces its latency.
    pub fn start(self: &Rc<Self>) -> std::io::Result<()> {
        if self.process.borrow().is_some() {
            return Ok(());
        }
        let (output, theirs) = UnixStream::pair()?;
        let (input, stdin) = UnixStream::pair()?;
        let local = glib::home_dir().join(".local/bin/claude");
        let mut c = Command::new(if local.exists() { local.as_os_str() } else { "claude".as_ref() });
        c.args([
            "-p",
            "--model",
            &self.profile.model(),
            "--system-prompt",
            &help::system_prompt(),
            "--setting-sources",
            "",
            "--strict-mcp-config",
        ])
        .args([
            "--tools",
            if self.profile == Profile::Web { "WebSearch" } else { "" },
            "--disable-slash-commands",
            "--no-session-persistence",
        ])
        .args(["--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .arg("--include-partial-messages")
        .current_dir("/")
        .stdin(Stdio::from(OwnedFd::from(stdin)))
        .stdout(Stdio::from(OwnedFd::from(theirs)))
        .stderr(Stdio::null());
        if self.profile == Profile::Web {
            c.args(["--allowedTools", "WebSearch"]);
        }
        for (key, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("CLAUDE")) {
            c.env_remove(key);
        }
        let child = c.spawn()?;
        let me = Rc::downgrade(self);
        let generation = self.generation.get();
        let source = line_reader::read_lines(output, move |line| {
            let Some(me) = me.upgrade().filter(|me| me.generation.get() == generation) else {
                return ControlFlow::Break;
            };
            me.last_activity.set(Instant::now());
            match line {
                Some(line) => {
                    if let Some(event) = parse_event(line) {
                        // Claude Code would keep retrying for minutes.
                        if line.contains("\"api_retry\"") {
                            me.shutdown();
                        }
                        me.emit(event);
                    }
                }
                None => {
                    if let Some(mut r) = me.process.take() {
                        r.source = None;
                        let _ = r.child.wait();
                    }
                    me.emit(Event::Failed("The assistant stopped unexpectedly. Ask again to restart it.".into()));
                }
            }
            if me.generation.get() == generation { ControlFlow::Continue } else { ControlFlow::Break }
        });
        self.process.replace(Some(Process { child, input, source }));
        Ok(())
    }

    fn emit(&self, event: Event) {
        if !self.busy.get() {
            return; // late output of a request that has already ended
        }
        if !matches!(event, Event::Text(_) | Event::Searching) {
            self.busy.set(false);
        }
        (self.on_event)(event);
    }

    fn send(&self, message: Value) -> bool {
        self.process.borrow_mut().as_mut().is_some_and(|r| r.input.write_all(format!("{message}\n").as_bytes()).is_ok())
    }

    pub fn ask(self: &Rc<Self>, question: &str) {
        let started = self.start();
        self.busy.set(true);
        self.last_activity.set(Instant::now());
        self.start_watchdog();
        let message = json!({"type": "user", "message": {"role": "user", "content": question}});
        if started.is_err() {
            self.emit(Event::Failed("Can't start Claude Code. Check that it works in a terminal: claude".into()));
        } else if !self.send(message) {
            self.shutdown();
            self.emit(Event::Failed("The assistant had stopped. Ask again to restart it.".into()));
        }
    }

    fn start_watchdog(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        let generation = self.generation.get();
        glib::timeout_add_seconds_local(5, move || {
            let Some(me) = me.upgrade().filter(|me| me.busy.get() && me.generation.get() == generation) else {
                return ControlFlow::Break;
            };
            if me.last_activity.get().elapsed() < RESPONSE_TIMEOUT {
                return ControlFlow::Continue;
            }
            me.shutdown();
            me.emit(Event::Failed("No answer for a minute. Check the connection and ask again.".into()));
            ControlFlow::Break
        });
    }

    /// Interrupts the answer but keeps the conversation. The process reports this as an error, which `parse_event`
    /// maps to [`Event::Done`].
    pub fn stop(&self) {
        self.send(json!({"type": "control_request", "request_id": "stop", "request": {"subtype": "interrupt"}}));
    }

    /// Terminates the process, which discards the conversation.
    pub fn shutdown(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(mut r) = self.process.take() {
            if let Some(source) = r.source.take() {
                source.remove();
            }
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
    }

    pub fn reset(&self) {
        self.busy.set(false);
        self.shutdown();
    }
}

impl Drop for Assistant {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Parses a line of Claude Code's `stream-json` output.
fn parse_event(line: &str) -> Option<Event> {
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
            Some(Event::Failed(describe_error(v["result"].as_str().unwrap_or(""))))
        }
        "result" => Some(Event::Done),
        "system" if v["subtype"] == "api_retry" => match (v["error_status"].as_u64(), v["attempt"].as_u64()?) {
            (None, 2..) => Some(Event::Failed(OFFLINE.into())),
            (Some(_), 4..) => Some(Event::Failed("Claude is overloaded right now. Try again in a moment.".into())),
            _ => None,
        },
        _ => None,
    }
}

const OFFLINE: &str = "No connection. Check the Wi-Fi and ask again. Commands with /, = and $ still work.";

/// Turns an error from Claude Code into a message for the user.
fn describe_error(error: &str) -> String {
    let e = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
    if has(&["login", "api key", "authenticat", "oauth"]) {
        "Not logged in. Run claude in a terminal and log in.".into()
    } else if has(&["limit"]) {
        format!("Claude's limit is reached. {}", error.lines().next().unwrap_or(""))
    } else if has(&["connect", "network", "fetch", "enotfound", "timed out", "timeout"]) {
        OFFLINE.into()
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
        assert_eq!(parse_event(text), Some(Event::Text("Hi".into())));
        let thinking = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hm"}}}"#;
        assert_eq!(parse_event(thinking), None);
        assert_eq!(parse_event(r#"{"type":"result","is_error":false,"result":"Hi"}"#), Some(Event::Done));
        assert_eq!(
            parse_event(r#"{"type":"result","is_error":true,"subtype":"error_during_execution"}"#),
            Some(Event::Done)
        );
        assert_eq!(parse_event("not json"), None);
    }

    #[test]
    fn notices_being_offline() {
        let retry = |n: u32, status: &str| {
            parse_event(&format!(r#"{{"type":"system","subtype":"api_retry","attempt":{n},"error_status":{status}}}"#))
        };
        assert_eq!(retry(1, "null"), None);
        assert_eq!(retry(2, "null"), Some(Event::Failed(OFFLINE.into())));
        assert_eq!(retry(2, "529"), None);
        assert!(matches!(retry(4, "529"), Some(Event::Failed(_))));
    }

    #[test]
    fn explains_errors() {
        assert!(describe_error("Invalid API key · Please run /login").starts_with("Not logged in"));
        assert!(describe_error("API Error: Unable to connect to API (ENOTFOUND)").starts_with("No connection"));
        assert!(describe_error("You've hit your limit · resets 3am").contains("resets 3am"));
    }
}
