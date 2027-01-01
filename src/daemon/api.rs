//! Requests to AI services over HTTP, and the parsing of their streamed replies.
//!
//! `curl` does the transfer. Everything is passed on its standard input, so that the API key never appears in the
//! process list.
use crate::assistant::{Event, OFFLINE, Profile};
use crate::config::{Config, Endpoint, Provider};
use serde_json::{Value, json};

const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Marks the line that `curl` prints after a transfer, followed by the HTTP status and its own exit code.
const STATUS_MARK: &str = "quip-transfer-status";
const MAX_ERROR_BODY: usize = 64 * 1024;

/// How to talk to an AI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Service {
    Anthropic,
    /// A service with OpenAI's interface.
    Compatible,
    /// The same on this computer, without a key.
    Local,
}

impl Service {
    pub fn of(config: &Config) -> Self {
        match config.provider {
            Provider::Local => Self::Local,
            _ if config.api.is_anthropic() => Self::Anthropic,
            _ => Self::Compatible,
        }
    }
}

pub struct Request {
    url: String,
    headers: Vec<String>,
    body: Option<String>,
}

impl Request {
    /// Formats the request as a `curl` configuration file.
    pub fn to_curl_config(&self) -> String {
        let quote = |s: &str| {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('"');
            for c in s.chars() {
                match c {
                    '\\' | '"' => out.extend(['\\', c]),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    c => out.push(c),
                }
            }
            out + "\""
        };
        let mut out = format!(
            "silent\nno-buffer\ngloboff\nproto = \"=http,https\"\nconnect-timeout = 10\nurl = {}\n\
             write-out = \"\\n{STATUS_MARK} %{{http_code}} %{{exitcode}}\\n\"\n",
            quote(&self.url)
        );
        for header in &self.headers {
            out += &format!("header = {}\n", quote(header));
        }
        if let Some(body) = &self.body {
            out += &format!("header = \"content-type: application/json\"\ndata-raw = {}\n", quote(body));
        }
        out
    }
}

/// Asks a service which models it has.
pub fn models_request(endpoint: &Endpoint) -> Request {
    Request { url: format!("{}/models", endpoint.url), headers: vec![], body: None }
}

/// Picks the first model that can chat.
pub fn first_model(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let mut ids = v["data"].as_array()?.iter().filter_map(|m| m["id"].as_str());
    ids.find(|id| !id.contains("embed")).map(String::from)
}

/// Builds the request for the Claude API.
pub fn anthropic_request(key: &str, model: &str, profile: Profile, system: &str, messages: &[Value]) -> Request {
    let mut headers = vec![format!("x-api-key: {key}"), format!("anthropic-version: {ANTHROPIC_VERSION}")];
    let id = match model {
        "haiku" => "claude-haiku-5-5",
        "sonnet" => "claude-sonnet-5-6",
        "opus" => "claude-opus-5-6",
        other => other,
    };
    let mut body = json!({
        "model": id,
        "max_tokens": 16000,
        "stream": true,
        "system": system,
        "messages": messages,
    });
    // Not every older model accepts these, so they are sent only for the current ones.
    if id != model {
        body["output_config"] = json!({"effort": if profile == Profile::Deep { "medium" } else { "low" }});
        if model != "haiku" {
            // A question that is declined by mistake is answered by another model.
            headers.push("anthropic-beta: server-side-fallback-2026-07-01".into());
            body["fallbacks"] = "default".into();
        }
    }
    if profile == Profile::Web {
        body["tools"] = json!([{
            "type": "web_search_20260318",
            "name": "web_search",
            "max_uses": 5,
            "allowed_callers": ["direct"],
        }]);
    }
    Request { url: ANTHROPIC_URL.into(), headers, body: Some(body.to_string()) }
}

/// Builds the request for services with OpenAI's chat completions interface.
pub fn openai_request(
    key: Option<&str>,
    endpoint: &Endpoint,
    model: &str,
    system: &str,
    messages: &[Value],
) -> Request {
    let mut all = vec![json!({"role": "system", "content": system})];
    all.extend_from_slice(messages);
    Request {
        url: format!("{}/chat/completions", endpoint.url),
        headers: key.map(|k| format!("authorization: Bearer {k}")).into_iter().collect(),
        body: Some(json!({"model": model, "stream": true, "messages": all}).to_string()),
    }
}

/// The end of a transfer.
#[derive(Debug, PartialEq)]
pub struct Status {
    pub http: u16,
    pub exit: u16,
}

/// Parses the line that `curl` prints at the end.
pub fn parse_status(line: &str) -> Option<Status> {
    let mut words = line.strip_prefix(STATUS_MARK)?.split_whitespace();
    Some(Status { http: words.next()?.parse().ok()?, exit: words.next()?.parse().ok()? })
}

/// Turns the lines of a reply into events.
pub struct Reply {
    service: Service,
    /// Output that isn't part of the event stream: usually the description of an error.
    pub body: String,
    has_text: bool,
}

impl Reply {
    pub fn new(service: Service) -> Self {
        Self { service, body: String::new(), has_text: false }
    }

    /// Processes one line. [`Event::Done`] and [`Event::Failed`] are final: later lines should be ignored.
    pub fn read(&mut self, line: &str) -> Option<Event> {
        if let Some(status) = parse_status(line) {
            return Some(self.finish(&status));
        }
        let Some(data) = line.strip_prefix("data:") else {
            if !line.starts_with("event:") && self.body.len() < MAX_ERROR_BODY {
                self.body += line;
                self.body.push('\n');
            }
            return None;
        };
        let data = data.trim();
        if data == "[DONE]" {
            return Some(self.done());
        }
        let v: Value = serde_json::from_str(data).ok()?;
        if !v["error"].is_null() {
            let status = if v["error"]["type"] == "overloaded_error" { 529 } else { 0 };
            return Some(Event::Failed(self.describe_error(status, data)));
        }
        let event = if self.service == Service::Anthropic {
            self.read_anthropic(&v)?
        } else {
            Event::Text(v["choices"][0]["delta"]["content"].as_str().filter(|t| !t.is_empty())?.into())
        };
        match event {
            Event::Text(_) => self.has_text = true,
            Event::Searching => self.has_text = false,
            _ => {}
        }
        Some(event)
    }

    fn read_anthropic(&self, v: &Value) -> Option<Event> {
        match v["type"].as_str()? {
            // After a fallback, another model starts the answer again.
            "content_block_start" => {
                matches!(v["content_block"]["type"].as_str(), Some("server_tool_use" | "fallback"))
                    .then_some(Event::Searching)
            }
            "content_block_delta" if v["delta"]["type"] == "text_delta" => {
                Some(Event::Text(v["delta"]["text"].as_str().filter(|t| !t.is_empty())?.into()))
            }
            "message_delta" if v["delta"]["stop_reason"] == "refusal" => {
                Some(Event::Failed("Claude declined to answer this. Try asking differently.".into()))
            }
            "message_stop" => Some(self.done()),
            _ => None,
        }
    }

    fn done(&self) -> Event {
        if self.has_text { Event::Done } else { Event::Failed("The answer came back empty. Ask again.".into()) }
    }

    fn finish(&self, status: &Status) -> Event {
        match (status.exit, status.http) {
            (0, 200..=299) if self.body.trim().is_empty() || self.has_text => self.done(),
            (0, 200..=299) => Event::Failed(self.describe_error(0, &self.body)),
            (0, code) => Event::Failed(self.describe_error(code, &self.body)),
            _ if self.has_text => Event::Failed("The connection broke off. Ask again.".into()),
            _ => Event::Failed(self.unreachable()),
        }
    }

    pub fn unreachable(&self) -> String {
        if self.service == Service::Local {
            "Can't reach the local AI. Start it (for Ollama: ollama serve) or check the address with :config.".into()
        } else {
            OFFLINE.into()
        }
    }

    /// Turns an error reply into a message for the user.
    pub fn describe_error(&self, status: u16, body: &str) -> String {
        let v: Value = serde_json::from_str(body.trim()).unwrap_or_default();
        let error = &v["error"];
        let detail = error["message"].as_str().or(error.as_str()).unwrap_or("no details").lines().next().unwrap_or("");
        let detail: String = detail.chars().take(200).collect();
        match status {
            // The detail may repeat parts of the key.
            401 | 403 if self.service != Service::Local => {
                "The API key isn't accepted. Copy a valid one and type :key to save it.".into()
            }
            402 => format!("The account has no credit left: {detail}"),
            429 => format!("A limit is reached: {detail}"),
            500.. => "The AI service has a problem or is overloaded. Try again in a moment.".into(),
            _ => format!("The AI service said: {detail}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(service: Service, lines: &[&str]) -> Vec<Event> {
        let mut reply = Reply::new(service);
        lines.iter().filter_map(|l| reply.read(l)).collect()
    }

    fn text(t: &str) -> Event {
        Event::Text(t.into())
    }

    #[test]
    fn reads_claude() {
        let events = read(
            Service::Anthropic,
            &[
                "event: message_start",
                r#"data: {"type":"message_start","message":{}}"#,
                "",
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#,
                r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Let me look"}}"#,
                r#"data: {"type":"content_block_start","index":2,"content_block":{"type":"server_tool_use"}}"#,
                r#"data: {"type":"content_block_delta","index":3,"delta":{"type":"text_delta","text":"Hi"}}"#,
                r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#,
                r#"data: {"type":"message_stop"}"#,
            ],
        );
        assert_eq!(events, [text("Let me look"), Event::Searching, text("Hi"), Event::Done]);
        let refusal =
            read(Service::Anthropic, &[r#"data: {"type":"message_delta","delta":{"stop_reason":"refusal"}}"#]);
        assert!(matches!(&refusal[..], [Event::Failed(why)] if why.contains("declined")));
    }

    #[test]
    fn reads_openai() {
        let hi = r#"data: {"choices":[{"delta":{"content":"Hi"}}]}"#;
        let thinking = r#"data: {"choices":[{"delta":{"content":"","reasoning":"hm"}}]}"#;
        assert_eq!(read(Service::Compatible, &[thinking, hi, "", "data: [DONE]"]), [text("Hi"), Event::Done]);
        // Some servers end the stream without a marker.
        assert_eq!(read(Service::Local, &[hi, "quip-transfer-status 200 0"]), [text("Hi"), Event::Done]);
        assert!(matches!(&read(Service::Local, &["data: [DONE]"])[..], [Event::Failed(_)]));
    }

    #[test]
    fn explains_errors() {
        let failure = |service, lines: &[&str]| match read(service, lines).pop() {
            Some(Event::Failed(why)) => why,
            other => panic!("{other:?}"),
        };
        let body = "{\n\"error\": {\"message\": \"Incorrect API key provided: sk-abc\"}\n}";
        let lines: Vec<&str> = body.lines().chain(["quip-transfer-status 401 0"]).collect();
        let why = failure(Service::Compatible, &lines);
        assert!(why.contains(":key") && !why.contains("sk-abc"));
        let missing = [r#"{"error":{"message":"model 'x' not found"}}"#, "quip-transfer-status 404 0"];
        assert!(failure(Service::Local, &missing).contains("model 'x' not found"));
        assert!(failure(Service::Local, &["quip-transfer-status 000 7"]).contains("ollama serve"));
        assert_eq!(failure(Service::Anthropic, &["quip-transfer-status 000 6"]), OFFLINE);
        let overloaded = r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        assert!(failure(Service::Anthropic, &[overloaded]).contains("overloaded"));
        let cut = [r#"data: {"choices":[{"delta":{"content":"Hi"}}]}"#, "quip-transfer-status 200 18"];
        assert!(failure(Service::Compatible, &cut).contains("broke off"));
    }

    #[test]
    fn quotes_the_configuration() {
        let request = Request {
            url: "http://localhost/v1".into(),
            headers: vec!["x-api-key: k".into()],
            body: Some("{\"a\":\"b\\n\"}\nurl = \"http://evil\"".into()),
        };
        let config = request.to_curl_config();
        assert!(config.ends_with("data-raw = \"{\\\"a\\\":\\\"b\\\\n\\\"}\\nurl = \\\"http://evil\\\"\"\n"));
        assert_eq!(config.lines().filter(|l| l.starts_with("url")).count(), 1);
    }

    #[test]
    fn builds_claude_requests() {
        let body = |model, profile| -> Value {
            serde_json::from_str(&anthropic_request("k", model, profile, "s", &[]).body.unwrap()).unwrap()
        };
        let haiku = body("haiku", Profile::Normal);
        assert_eq!((haiku["model"].as_str(), haiku.get("fallbacks")), (Some("claude-haiku-5-5"), None));
        assert_eq!(body("sonnet", Profile::Deep)["fallbacks"], "default");
        assert!(body("claude-haiku-4-5", Profile::Normal).get("output_config").is_none());
        assert_eq!(body("haiku", Profile::Web)["tools"][0]["name"], "web_search");
    }

    #[test]
    fn picks_a_chat_model() {
        let list = r#"{"object":"list","data":[{"id":"nomic-embed-text"},{"id":"llama3.2:3b"}]}"#;
        assert_eq!(first_model(list).as_deref(), Some("llama3.2:3b"));
        assert_eq!(first_model(r#"{"data":[]}"#), None);
        assert_eq!(first_model(r#"{"data":null}"#), None);
    }
}
