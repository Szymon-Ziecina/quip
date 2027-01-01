//! The conversation with the AI, through Claude Code or an API.
//!
//! Claude Code runs as one subprocess per conversation. It gets no tools (except web search for [`Profile::Web`]) and
//! ignores the user's Claude Code settings. For the APIs, the conversation is kept here and every question is a request
//! of its own, see [`api`](crate::api).
use crate::api::Service;
use crate::config::Provider;
use crate::{api, api_key, config, help, line_reader};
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

/// A request fails after this long without any output.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// A local AI may first have to load a large model.
const LOCAL_RESPONSE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, PartialEq)]
pub enum Event {
    Text(String),
    /// A web search has started. Text received so far should be discarded.
    Searching,
    Done,
    /// The request failed, with a message for the user.
    Failed(String),
}

/// Claude Code, or a single API request.
struct Process {
    child: Child,
    input: UnixStream,
    source: Option<glib::SourceId>,
}

/// The conversation with an API.
#[derive(Default)]
struct Chat {
    messages: Vec<Value>,
    /// The answer received so far.
    answer: String,
    /// The model in use, once known.
    model: String,
}

pub struct Assistant {
    pub profile: Profile,
    provider: Cell<Provider>,
    /// Who the current conversation is with.
    recipient: RefCell<String>,
    process: RefCell<Option<Process>>,
    chat: RefCell<Chat>,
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
            provider: Cell::new(config::get().provider),
            recipient: RefCell::new(config::get().recipient()),
            process: RefCell::default(),
            chat: RefCell::default(),
            busy: Cell::new(false),
            generation: Cell::new(0),
            last_activity: Cell::new(Instant::now()),
            on_event: Box::new(on_event),
        })
    }

    pub fn is_busy(&self) -> bool {
        self.busy.get()
    }

    /// Whether there is a conversation that the next question continues.
    pub fn is_running(&self) -> bool {
        match self.provider.get() {
            Provider::Claude => self.process.borrow().is_some(),
            _ => !self.chat.borrow().messages.is_empty(),
        }
    }

    /// The name of the model that answers.
    pub fn model(&self) -> String {
        let used = self.chat.borrow().model.clone();
        if used.is_empty() { config::get().active_model(self.profile == Profile::Deep).into() } else { used }
    }

    /// Starts Claude Code if it is used and isn't running. Doing this before the first question reduces its latency.
    pub fn start(self: &Rc<Self>) -> std::io::Result<()> {
        let provider = config::get().provider;
        let recipient = config::get().recipient();
        if self.recipient.replace(recipient.clone()) != recipient {
            self.shutdown();
        }
        self.provider.set(provider);
        if provider != Provider::Claude || self.process.borrow().is_some() {
            return Ok(());
        }
        let (output, theirs) = UnixStream::pair()?;
        let (input, stdin) = UnixStream::pair()?;
        let local = glib::home_dir().join(".local/bin/claude");
        let mut c = Command::new(if local.exists() { local.as_os_str() } else { "claude".as_ref() });
        c.args([
            "-p",
            "--model",
            &self.model(),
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
        if self.provider.get() != Provider::Claude {
            return self.ask_api(question);
        }
        self.busy.set(true);
        self.last_activity.set(Instant::now());
        self.start_watchdog();
        let message = json!({"type": "user", "message": {"role": "user", "content": question}});
        if started.is_err() {
            self.emit(Event::Failed(
                "Can't start Claude Code. Check that it works in a terminal: claude. Or choose another AI with :ai."
                    .into(),
            ));
        } else if !self.send(message) {
            self.shutdown();
            self.emit(Event::Failed("The assistant had stopped. Ask again to restart it.".into()));
        }
    }

    // --- APIs ---

    fn ask_api(self: &Rc<Self>, question: &str) {
        self.end_process();
        self.busy.set(true);
        self.last_activity.set(Instant::now());
        self.start_watchdog();
        let config = config::get();
        {
            let mut chat = self.chat.borrow_mut();
            chat.messages.push(json!({"role": "user", "content": question}));
            chat.answer.clear();
            let wanted = config.active_model(self.profile == Profile::Deep);
            if !wanted.is_empty() {
                chat.model = wanted.into();
            }
        }
        if !self.chat.borrow().model.is_empty() {
            self.request_answer();
        } else if self.provider.get() == Provider::Local {
            self.find_local_model();
        } else {
            self.finish(Event::Failed("Choose a model first, by its exact name: :ai api NAME".into()));
        }
    }

    /// Asks the local server for its models and continues with the first one.
    fn find_local_model(self: &Rc<Self>) {
        let mut list = String::new();
        self.transfer(&api::models_request(&config::get().local), move |me, line| {
            let Some(status) = api::parse_status(line) else {
                list += line;
                return false;
            };
            let reply = api::Reply::new(Service::Local);
            me.end_transfer();
            if status.exit != 0 {
                me.finish(Event::Failed(reply.unreachable()));
            } else if !(200..300).contains(&status.http) {
                me.finish(Event::Failed(reply.describe_error(status.http, &list)));
            } else if let Some(model) = api::first_model(&list) {
                me.chat.borrow_mut().model = model;
                me.request_answer();
            } else {
                me.finish(Event::Failed("The local AI has no model yet. For Ollama: ollama pull NAME".into()));
            }
            true
        });
    }

    fn request_answer(self: &Rc<Self>) {
        let config = config::get();
        let service = Service::of(&config);
        let key = api_key::load(&config.api).filter(|_| service != Service::Local);
        if service != Service::Local && key.is_none() {
            return self
                .finish(Event::Failed("There is no API key yet. Copy yours, then type :key to save it.".into()));
        }
        let system = help::system_prompt();
        let request = {
            let chat = self.chat.borrow();
            match service {
                Service::Anthropic => api::anthropic_request(
                    key.as_deref().unwrap_or_default(),
                    &chat.model,
                    self.profile,
                    &system,
                    &chat.messages,
                ),
                Service::Local => api::openai_request(None, &config.local, &chat.model, &system, &chat.messages),
                Service::Compatible => {
                    api::openai_request(key.as_deref(), &config.api, &chat.model, &system, &chat.messages)
                }
            }
        };
        let mut reply = api::Reply::new(service);
        self.transfer(&request, move |me, line| {
            let Some(event) = reply.read(line) else { return false };
            match &event {
                Event::Text(text) => me.chat.borrow_mut().answer += text,
                Event::Searching => me.chat.borrow_mut().answer.clear(),
                Event::Done | Event::Failed(_) => {
                    me.end_transfer();
                    me.finish(event);
                    return true;
                }
            }
            me.emit(event);
            false
        });
    }

    /// Runs `curl` and calls `on_line` with its output until that returns `true`.
    fn transfer(self: &Rc<Self>, request: &api::Request, mut on_line: impl FnMut(&Rc<Self>, &str) -> bool + 'static) {
        let start = || -> std::io::Result<(Child, UnixStream, UnixStream)> {
            let (output, stdout) = UnixStream::pair()?;
            let (mut input, stdin) = UnixStream::pair()?;
            let child = Command::new("curl")
                // --disable has to come first: it ignores the user's ~/.curlrc.
                .args(["--disable", "--config", "-"])
                .current_dir("/")
                .stdin(Stdio::from(OwnedFd::from(stdin)))
                .stdout(Stdio::from(OwnedFd::from(stdout)))
                .stderr(Stdio::null())
                .spawn()?;
            input.write_all(request.to_curl_config().as_bytes())?;
            input.shutdown(std::net::Shutdown::Write)?;
            Ok((child, input, output))
        };
        let Ok((child, input, output)) = start() else {
            return self
                .finish(Event::Failed("Can't start curl, which is needed for this AI. Is it installed?".into()));
        };
        let me = Rc::downgrade(self);
        let generation = self.generation.get();
        let source = line_reader::read_lines(output, move |line| {
            let Some(me) = me.upgrade().filter(|me| me.generation.get() == generation) else {
                return ControlFlow::Break;
            };
            me.last_activity.set(Instant::now());
            let finished = match line {
                Some(line) => on_line(&me, line),
                None => {
                    me.end_transfer();
                    me.finish(Event::Failed("The request stopped unexpectedly. Ask again.".into()));
                    true
                }
            };
            if finished { ControlFlow::Break } else { ControlFlow::Continue }
        });
        self.process.replace(Some(Process { child, input, source }));
    }

    /// Ends the transfer from within its own callback, which removes the source by returning `Break`.
    fn end_transfer(&self) {
        if let Some(mut process) = self.process.take() {
            process.source = None;
            let _ = process.child.kill();
            let _ = process.child.wait();
        }
    }

    /// Completes the conversation with the answer, or removes a question that has none, and reports the result.
    fn finish(&self, event: Event) {
        {
            let mut chat = self.chat.borrow_mut();
            let answer = std::mem::take(&mut chat.answer);
            if event == Event::Done && !answer.trim().is_empty() {
                chat.messages.push(json!({"role": "assistant", "content": answer}));
            } else {
                chat.messages.pop();
            }
        }
        self.emit(event);
    }

    fn start_watchdog(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        let generation = self.generation.get();
        glib::timeout_add_seconds_local(5, move || {
            let Some(me) = me.upgrade().filter(|me| me.busy.get() && me.generation.get() == generation) else {
                return ControlFlow::Break;
            };
            let local = me.provider.get() == Provider::Local;
            if me.last_activity.get().elapsed() < if local { LOCAL_RESPONSE_TIMEOUT } else { RESPONSE_TIMEOUT } {
                return ControlFlow::Continue;
            }
            let why = if local {
                "The local AI hasn't answered for five minutes. A smaller model may help."
            } else {
                "No answer for a minute. Check the connection and ask again."
            };
            if me.provider.get() == Provider::Claude {
                me.shutdown();
                me.emit(Event::Failed(why.into()));
            } else {
                me.end_process();
                me.finish(Event::Failed(why.into()));
            }
            ControlFlow::Break
        });
    }

    /// Interrupts the answer but keeps the conversation. Claude Code reports this as an error, which `parse_event`
    /// maps to [`Event::Done`].
    pub fn stop(&self) {
        if self.provider.get() != Provider::Claude {
            if self.busy.get() {
                self.end_process();
                self.finish(Event::Done);
            }
            return;
        }
        self.send(json!({"type": "control_request", "request_id": "stop", "request": {"subtype": "interrupt"}}));
    }

    /// Discards the conversation.
    pub fn shutdown(&self) {
        self.end_process();
        self.chat.take();
    }

    fn end_process(&self) {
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

pub const OFFLINE: &str = "No connection. Check the Wi-Fi and ask again. Commands with /, = and $ still work.";

/// Turns an error from Claude Code into a message for the user.
fn describe_error(error: &str) -> String {
    let e = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
    if has(&["login", "api key", "authenticat", "oauth"]) {
        "Not logged in. Run claude in a terminal and log in, or choose another AI with :ai.".into()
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
