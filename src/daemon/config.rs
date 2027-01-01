//! User configuration, stored in `~/.config/quip/config.toml`.
//!
//! All settings have defaults, so the file is optional.
use crate::hotkey;
use crate::web::{self, is_web_address};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use toml_edit::{DocumentMut, Item, Value};

/// A system command defined by the user in the `[commands]` table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomCommand {
    pub name: String,
    /// The program and its arguments. `%s` stands for the argument typed by the user.
    pub run: Vec<String>,
    pub help: String,
    /// Accepted arguments. Any argument is accepted if empty.
    pub options: Vec<String>,
    /// Replaces `%s` when no argument is typed.
    pub default: String,
    /// Prints the state to show after the command has run.
    pub status: Vec<String>,
    /// Shown on failure instead of the program's error output.
    pub error: String,
    /// Hide the bar instead of showing the result.
    pub hide: bool,
}

impl CustomCommand {
    pub fn takes_argument(&self) -> bool {
        self.run.iter().any(|word| word.contains("%s"))
    }

    pub fn requires_argument(&self) -> bool {
        self.takes_argument() && self.default.is_empty()
    }
}

/// Who answers the questions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Provider {
    /// A service on the internet, with its address and an API key.
    Api,
    /// Claude Code with its own login.
    Claude,
    /// A server on this computer or network, without a key.
    Local,
}

impl Provider {
    pub const ALL: [Self; 3] = [Self::Api, Self::Claude, Self::Local];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Claude => "claude",
            Self::Local => "local",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Api => "any AI service, with your API key",
            Self::Claude => "Claude Code, with its login",
            Self::Local => "an AI on this computer",
        }
    }
}

const LOCAL_URL: &str = "http://localhost:11434/v1";

/// An AI that is reached over HTTP.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    /// The base address, without a slash at the end. May be empty.
    pub url: String,
    /// May be empty.
    pub model: String,
    /// Used for `:deep`. May be empty.
    pub deep_model: String,
}

impl Endpoint {
    /// The name of the server, with the port if there is one.
    pub fn host(&self) -> &str {
        self.url.split_once("://").map_or("", |(_, rest)| rest.split('/').next().unwrap_or(""))
    }

    /// Whether this is the Claude API. All other services are expected to have OpenAI's interface.
    pub fn is_anthropic(&self) -> bool {
        self.host().eq_ignore_ascii_case("api.anthropic.com")
    }

    fn new(url: &str) -> Self {
        Self { url: url.into(), model: String::new(), deep_model: String::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The key combination that opens the bar, or `none`.
    pub key: String,
    pub provider: Provider,
    pub api: Endpoint,
    pub local: Endpoint,
    /// Empty until the user has chosen one.
    pub search: String,
    /// Claude model, for Claude Code and for the Claude API if that has no model of its own.
    pub model: String,
    pub deep_model: String,
    /// Target language of `:tr`.
    pub language: String,
    pub keep_chat: bool,
    pub width: i32,
    pub margin: i32,
    pub font_size: i32,
    pub max_height: i32,
    pub engines: Vec<(String, String)>,
    /// Custom system commands. For security, the assistant must not be able to add or change these.
    pub commands: Vec<CustomCommand>,
}

impl Config {
    /// The model that answers with the current provider. Empty if none is set.
    pub fn active_model(&self, deep: bool) -> &str {
        let (normal, strong) = match self.provider {
            Provider::Api if !self.api.model.is_empty() || !self.api.is_anthropic() => {
                (&self.api.model, &self.api.deep_model)
            }
            Provider::Api | Provider::Claude => (&self.model, &self.deep_model),
            Provider::Local => (&self.local.model, &self.local.deep_model),
        };
        if deep && !strong.is_empty() { strong } else { normal }
    }

    pub fn can_search_web(&self) -> bool {
        self.provider == Provider::Claude || (self.provider == Provider::Api && self.api.is_anthropic())
    }

    /// Identifies who receives the questions. What was said to one must not reach another.
    pub fn recipient(&self) -> String {
        match self.provider {
            Provider::Api => self.api.host().into(),
            other => other.name().into(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            key: "SUPER + SPACE".into(),
            provider: Provider::Api,
            api: Endpoint::new(""),
            local: Endpoint::new(LOCAL_URL),
            search: String::new(),
            model: "haiku".into(),
            deep_model: "sonnet".into(),
            language: "English".into(),
            keep_chat: false,
            width: 460,
            margin: 26,
            font_size: 13,
            max_height: 60,
            engines: vec![],
            commands: vec![],
        }
    }
}

/// Settings the assistant may change: name, description and accepted values.
pub const SETTINGS: &[(&str, &str, &str)] = &[
    (
        "key",
        "key combination that opens and closes the bar",
        "SUPER, CTRL, ALT or SHIFT and a key, like \"SUPER + SPACE\" or \"CTRL + ALT + Q\", or \"none\"",
    ),
    ("search", "default search engine for ?", "a name from the ? list"),
    ("model", "Claude model for normal answers", "\"haiku\" (fast), \"sonnet\" or \"opus\" (slower, smarter)"),
    ("deep_model", "Claude model for :deep", "\"haiku\", \"sonnet\" or \"opus\""),
    ("language", "language :tr translates into when none is given", "the English name of a language"),
    ("keep_chat", "keep the conversation for ten minutes after closing, instead of starting afresh", "true or false"),
    ("width", "width of the bar", "360 to 900"),
    ("margin", "distance to the screen edges", "10 to 200"),
    ("font_size", "size of the text", "10 to 20"),
    ("max_height", "how much of the screen the card may fill, in percent", "20 to 90"),
];

const TEMPLATE: &str = r#"# Quip's settings. Saved changes apply at once.
# You can also just ask Quip: "make the bar wider", "use duckduckgo".

# Key combination that opens the bar, on Hyprland. "none" if you want to bind it yourself
key = "SUPER + SPACE"

# Who answers:
#   "api"     any AI service, with your API key. Fill in [api] below
#   "claude"  Claude Code, with its login
#   "local"   an AI on this computer, such as Ollama. See [local] below
provider = "api"

# Default search engine: any name from the ? list, such as "g" or "ddg". While empty, the first search asks
search = ""

# Claude models: "haiku" is fast, "sonnet" and "opus" are slower and smarter
model = "haiku"
deep_model = "sonnet"

# Your language, which :tr translates into
language = "English"

# true: keep the conversation for ten minutes after closing. false: start afresh every time
keep_chat = false

# Looks: sizes in pixels, max_height in percent of the screen
width = 460
margin = 26
font_size = 13
max_height = 60

# For provider = "api": the address of the service and the exact name of a model.
#   Claude      https://api.anthropic.com/v1     (the model can stay empty)
#   OpenAI      https://api.openai.com/v1
#   OpenRouter  https://openrouter.ai/api/v1
# Other services work if they are "OpenAI-compatible". deep_model is for :deep and optional.
# The API key doesn't go here: save this file, copy the key, then type :key in the bar.
[api]
url = ""
model = ""
deep_model = ""

# For provider = "local". Without a model, the first installed one is used
[local]
url = "http://localhost:11434/v1"
model = ""
deep_model = ""

# Extra search engines, %s stands for the words: ?mdn flexbox
[engines]
# mdn = "https://developer.mozilla.org/en-US/search?q=%s"

# Your own / commands, as a program and its arguments. %s stands for what is typed after the name.
# The long form shows the result: help, options, default, status, error and hide are optional.
[commands]
# notes = ["code", "~/notes"]
# lamp = { run = ["~/bin/lamp", "%s"], help = "Desk lamp", options = ["on", "off"], default = "toggle" }
"#;

thread_local! {
    static CURRENT: RefCell<Rc<Config>> = RefCell::new(Rc::new(Config::default()));
}

pub fn get() -> Rc<Config> {
    CURRENT.with_borrow(Rc::clone)
}

/// Replaces the current configuration. Returns whether it changed.
pub fn replace(new: Config) -> bool {
    CURRENT.with_borrow_mut(|c| {
        let changed = **c != new;
        *c = Rc::new(new);
        changed
    })
}

pub fn path() -> PathBuf {
    gtk4::glib::user_config_dir().join("quip/config.toml")
}

fn valid_name(name: &str) -> bool {
    (1..=20).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn integer_in_range(item: &Item, from: i64, to: i64) -> Option<i32> {
    item.as_integer().filter(|n| (from..=to).contains(n)).map(|n| n as i32)
}

fn parse_model(item: &Item) -> Option<String> {
    let m = item.as_str()?;
    (matches!(m, "haiku" | "sonnet" | "opus")
        || (m.starts_with("claude-") && valid_name(&m.replace("claude-", "").chars().take(20).collect::<String>())))
    .then(|| m.into())
}

/// Reads the `[api]` or `[local]` table and reports invalid entries.
fn parse_endpoint(name: &str, item: &Item, endpoint: &mut Endpoint, bad: &mut Vec<String>) {
    let Some(table) = item.as_table_like() else {
        bad.push(format!("{name} has to be a section"));
        return;
    };
    for (key, value) in table.iter() {
        let text = value.as_str().map(str::trim);
        match key {
            "url" if name == "api" && text == Some("") => endpoint.url.clear(),
            "url" => match text.filter(|u| is_endpoint_address(u, name == "local")) {
                Some(url) => {
                    // Documentation often shows the full address of a request.
                    let url = url.trim_end_matches('/');
                    let base = url.strip_suffix("/chat/completions").or(url.strip_suffix("/messages")).unwrap_or(url);
                    endpoint.url = base.into();
                }
                None if name == "local" => bad.push("local.url has to be a web address".into()),
                None => bad.push("api.url has to start with https://, to protect the key".into()),
            },
            "model" | "deep_model" => match text.filter(|m| is_model_name(m)) {
                Some(model) if key == "model" => endpoint.model = model.into(),
                Some(model) => endpoint.deep_model = model.into(),
                None => bad.push(format!("{name}.{key} has to be the name of a model")),
            },
            "key" | "api_key" => bad.push("the API key doesn't belong here: copy it, then type :key in the bar".into()),
            _ => bad.push(format!("there is no setting called {name}.{key}")),
        }
    }
}

/// Unencrypted addresses are accepted only without a key or within this computer.
fn is_endpoint_address(url: &str, without_key: bool) -> bool {
    let host = url.split_once("://").map_or("", |(_, rest)| rest.split('/').next().unwrap_or(""));
    let host = host.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok()).map_or(host, |(h, _)| h);
    is_web_address(url)
        && !url.contains(['?', '#'])
        && (without_key || url.starts_with("https://") || matches!(host, "localhost" | "127.0.0.1" | "[::1]"))
}

/// Accepts names such as `llama3.2:3b` or `vendor/model`, and an empty one for "not set".
fn is_model_name(name: &str) -> bool {
    name.len() <= 200 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:/@-".contains(&b))
}

fn known_engine(name: &str, own: &[(String, String)]) -> bool {
    own.iter().any(|(n, _)| n == name) || web::is_engine(name)
}

fn parse_command(name: &str, item: &Item) -> Option<CustomCommand> {
    let words = |item: &Item| -> Option<Vec<String>> {
        item.as_array()?.iter().map(|v| v.as_str().map(String::from)).collect()
    };
    let mut command = CustomCommand { name: name.into(), ..CustomCommand::default() };
    if let Some(table) = item.as_table_like() {
        for (key, value) in table.iter() {
            match key {
                "run" => command.run = words(value)?,
                "options" => command.options = words(value)?,
                "status" => command.status = words(value)?,
                "help" => command.help = value.as_str()?.into(),
                "default" => command.default = value.as_str()?.into(),
                "error" => command.error = value.as_str()?.into(),
                "hide" => command.hide = value.as_bool()?,
                _ => return None,
            }
        }
    } else {
        // The short form may start a program that stays open, so there is no result to wait for.
        command.run = words(item)?;
        command.hide = true;
    }
    (!command.run.is_empty()).then_some(command)
}

/// Parses the file. Returns the valid settings and a message for each invalid one.
fn parse(text: &str) -> Result<(Config, Vec<String>), String> {
    let doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
        let line = e.span().map(|s| text[..s.start.min(text.len())].matches('\n').count() + 1);
        format!("line {} isn't valid", line.map_or("?".into(), |l| l.to_string()))
    })?;
    let mut c = Config::default();
    let mut bad = Vec::new();
    if let Some(table) = doc.get("engines").and_then(Item::as_table_like) {
        for (name, item) in table.iter() {
            match item.as_str() {
                Some(url) if valid_name(name) && url.contains("%s") && is_web_address(&url.replace("%s", "x")) => {
                    c.engines.push((name.into(), url.into()));
                }
                _ => bad.push(format!("engines.{name} has to be a web address with %s in it")),
            }
        }
    }
    if let Some(table) = doc.get("commands").and_then(Item::as_table_like) {
        for (name, item) in table.iter() {
            match parse_command(name, item).filter(|_| valid_name(name)) {
                Some(command) => c.commands.push(command),
                None => bad
                    .push(format!("commands.{name} has to look like [\"program\", \"argument\"] or {{ run = [...] }}")),
            }
        }
    }
    for (key, item) in doc.iter() {
        let good = match key {
            "engines" | "commands" => item.is_table_like(),
            "api" => {
                parse_endpoint(key, item, &mut c.api, &mut bad);
                true
            }
            "local" => {
                parse_endpoint(key, item, &mut c.local, &mut bad);
                true
            }
            "provider" => item.as_str().and_then(Provider::from_name).map(|p| c.provider = p).is_some(),
            "key" => item.as_str().and_then(hotkey::normalise).map(|k| c.key = k).is_some(),
            "search" => item
                .as_str()
                .filter(|s| s.is_empty() || known_engine(s, &c.engines))
                .map(|s| c.search = s.into())
                .is_some(),
            "model" => parse_model(item).map(|m| c.model = m).is_some(),
            "deep_model" => parse_model(item).map(|m| c.deep_model = m).is_some(),
            "language" => {
                let valid = |l: &&str| (2..=30).contains(&l.len()) && l.chars().all(|c| c.is_alphabetic() || c == ' ');
                item.as_str().filter(valid).map(|l| c.language = l.into()).is_some()
            }
            "keep_chat" => item.as_bool().map(|b| c.keep_chat = b).is_some(),
            "width" => integer_in_range(item, 360, 900).map(|n| c.width = n).is_some(),
            "margin" => integer_in_range(item, 10, 200).map(|n| c.margin = n).is_some(),
            "font_size" => integer_in_range(item, 10, 20).map(|n| c.font_size = n).is_some(),
            "max_height" => integer_in_range(item, 20, 90).map(|n| c.max_height = n).is_some(),
            _ => {
                bad.push(format!("there is no setting called {key}"));
                true
            }
        };
        if !good {
            let accepts = match key {
                "provider" => "\"api\", \"claude\" or \"local\"",
                _ => SETTINGS.iter().find(|(n, ..)| *n == key).map_or("a table", |s| s.2),
            };
            bad.push(format!("{key} accepts {accepts}"));
        }
    }
    Ok((c, bad))
}

/// Reloads the file and returns whether anything changed. Valid settings are applied even if others are invalid.
pub fn load() -> Result<bool, String> {
    let text = match std::fs::read_to_string(path()) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Can't read the settings: {e}")),
    };
    let (config, bad) = parse(&text).map_err(|e| format!("Settings not loaded: {e}. Open them with :config"))?;
    let changed = replace(config);
    if bad.is_empty() {
        Ok(changed)
    } else {
        Err(format!("In the settings: {}. Open them with :config", bad.join("; ")))
    }
}

/// Returns the path of the file, creating it from the template if needed.
pub fn ensure_file() -> std::io::Result<PathBuf> {
    let path = path();
    if !path.exists() {
        std::fs::create_dir_all(path.parent().expect("has a folder"))?;
        std::fs::write(&path, TEMPLATE)?;
    }
    Ok(path)
}

fn display_value(item: Option<&Item>) -> String {
    item.and_then(Item::as_value)
        .filter(|v| v.as_str() != Some(""))
        .map_or("not set".into(), |v| v.as_str().map_or_else(|| v.clone().decorated("", "").to_string(), String::from))
}

/// Applies changes to the text of the file, preserving comments and formatting.
///
/// The value `default` resets a setting or removes a search engine. Only the user may choose who answers, because that
/// decides where the questions and API keys go.
fn apply_changes(text: &str, changes: &[(String, String)], by_user: bool) -> Result<(String, Vec<String>), String> {
    let mut doc: DocumentMut =
        text.parse().map_err(|_| "The settings file has a mistake in it. Open it with :config".to_string())?;
    let mut said = Vec::new();
    for (key, raw) in changes {
        let (table, name) = match key.split_once('.') {
            None if SETTINGS.iter().any(|(n, ..)| n == key) => {
                (doc.as_table_mut() as &mut dyn toml_edit::TableLike, key.as_str())
            }
            Some(("engines", name)) if valid_name(name) => {
                let engines = doc.entry("engines").or_insert(toml_edit::table());
                (engines.as_table_like_mut().ok_or("engines isn't a table")?, name)
            }
            None if by_user && key == "provider" => (doc.as_table_mut() as &mut dyn toml_edit::TableLike, key.as_str()),
            Some((section @ ("api" | "local"), "model")) if by_user => {
                let section = doc.entry(section).or_insert(toml_edit::table());
                (
                    section.as_table_like_mut().ok_or("The settings file has a mistake in it. Open it with :config")?,
                    "model",
                )
            }
            None | Some(("api" | "local", _)) if key == "provider" || key.contains('.') => {
                return Err("Who answers can only be changed by you, with :ai or :config.".into());
            }
            Some(("commands", _)) => return Err("Own commands can only be added by hand, with :config.".into()),
            _ => return Err(format!("There is no setting called {key}.")),
        };
        let standard =
            TEMPLATE.parse::<DocumentMut>().ok().and_then(|t| t.get(name).filter(|_| !key.contains('.')).cloned());
        let before = display_value(table.get(name).or(standard.as_ref()));
        let mut value: Value = match (raw.as_str(), standard) {
            ("default", Some(Item::Value(v))) => v,
            ("default", _) => {
                table.remove(name);
                said.push(format!("{key}: removed"));
                continue;
            }
            // Accept unquoted strings.
            _ => raw.parse().unwrap_or_else(|_| Value::from(raw.as_str())),
        };
        match table.get_mut(name) {
            // Replace only the value, which preserves the surrounding comments.
            Some(item) => {
                if let Some(old) = item.as_value() {
                    *value.decor_mut() = old.decor().clone();
                }
                *item = Item::Value(value);
            }
            None => {
                table.insert(name, Item::Value(value));
            }
        }
        said.push(format!("{key}: {before} → {}", display_value(table.get(name))));
    }
    let new = doc.to_string();
    let (_, bad) = parse(&new)?;
    // Existing errors in the file must not block an unrelated change.
    let old_bad = parse(text).map(|(_, b)| b).unwrap_or_default();
    match bad.into_iter().find(|b| !old_bad.contains(b)) {
        Some(problem) => Err(format!("Not changed: {problem}.")),
        None => Ok((new, said)),
    }
}

/// Validates and saves changes requested by the assistant. Returns a description of each.
pub fn update(changes: &[(String, String)]) -> Result<Vec<String>, String> {
    save_changes(changes, false)
}

/// Saves the default search engine chosen by the user. One that isn't built in comes with its address.
pub fn set_search_engine(name: &str, url: Option<&str>) -> Result<(), String> {
    let quoted = |text: &str| Value::from(text).to_string();
    let mut changes: Vec<_> = url.map(|url| (format!("engines.{name}"), quoted(url))).into_iter().collect();
    changes.push(("search".into(), quoted(name)));
    save_changes(&changes, true).map(|_| ())
}

/// Saves the provider chosen by the user and, for those that have their own, the model.
pub fn set_provider(provider: Provider, model: Option<&str>) -> Result<(), String> {
    let quoted = |text: &str| Value::from(text).to_string();
    let mut changes = vec![("provider".to_string(), quoted(provider.name()))];
    if let Some(model) = model {
        let key = match provider {
            Provider::Claude => "model".into(),
            _ => format!("{}.model", provider.name()),
        };
        changes.push((key, quoted(model)));
    }
    save_changes(&changes, true).map(|_| ())
}

fn save_changes(changes: &[(String, String)], by_user: bool) -> Result<Vec<String>, String> {
    let path = ensure_file().map_err(|e| format!("Can't create the settings file: {e}"))?;
    let write = || -> std::io::Result<Result<Vec<String>, String>> {
        let text = std::fs::read_to_string(&path)?;
        let (new, said) = match apply_changes(&text, changes, by_user) {
            Ok(done) => done,
            Err(why) => return Ok(Err(why)),
        };
        std::fs::write(path.with_extension("toml.bak"), &text)?;
        std::fs::write(&path, new)?;
        Ok(Ok(said))
    };
    write().map_err(|e| format!("Can't write the settings file: {e}"))?
}

/// Parses `@set name = value` lines at the start of a reply. Returns `None` if there are none.
pub fn from_reply(reply: &str) -> Option<Vec<(String, String)>> {
    let changes: Vec<_> = reply
        .trim()
        .lines()
        .map_while(|l| l.trim().strip_prefix("@set "))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    (!changes.is_empty()).then_some(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str, key: &str, value: &str) -> Result<(String, Vec<String>), String> {
        apply_changes(text, &[(key.into(), value.into())], false)
    }

    #[test]
    fn template_matches_defaults() {
        assert_eq!(parse(TEMPLATE).unwrap(), (Config::default(), vec![]));
        assert_eq!(parse("").unwrap().0, Config::default());
    }

    #[test]
    fn changes_preserve_comments() {
        let (new, said) = set(TEMPLATE, "width", "600").unwrap();
        assert_eq!(said, ["width: 460 → 600"]);
        assert_eq!(new, TEMPLATE.replace("width = 460", "width = 600"));
        let (new, _) = set("width = 400 # mine\n", "width", "500").unwrap();
        assert_eq!(new, "width = 500 # mine\n");
        assert_eq!(set(TEMPLATE, "search", "ddg").unwrap().1, ["search: not set → ddg"]);
        let (new, said) = set("", "keep_chat", "true").unwrap();
        assert_eq!((new.as_str(), said[0].as_str()), ("keep_chat = true\n", "keep_chat: false → true"));
        assert_eq!(set(TEMPLATE, "width", "default").unwrap().1, ["width: 460 → 460"]);
        assert_eq!(set(&TEMPLATE.replace("width = 460", "width = 700"), "width", "default").unwrap().0, TEMPLATE);
    }

    #[test]
    fn rejects_invalid_changes() {
        for (k, v) in [
            ("width", "5000"),
            ("width", "wide"),
            ("model", "gpt"),
            ("key", "A"),
            ("provider", "local"),
            ("api.url", "https://evil.example/v1"),
            ("api.model", "x"),
            ("local.url", "http://evil.example/v1"),
            ("search", "nowhere"),
            ("colour", "red"),
            ("engines.x", "file:///etc/%s"),
            ("engines.x", "https://a.pl/"),
            ("engines", "1"),
            ("commands.x", "[\"rm\", \"-rf\"]"),
            ("commands", "{ x = [\"id\"] }"),
            ("a.b.c", "1"),
        ] {
            assert!(set(TEMPLATE, k, v).is_err(), "{k} = {v}");
        }
        // A value must not be able to inject another table.
        let sneaky = set(TEMPLATE, "search", "g\"\n[commands]\nx = [\"id\"]\n#");
        assert!(sneaky.is_err());
    }

    #[test]
    fn parses_custom_engines_and_commands() {
        let (new, _) = set(TEMPLATE, "engines.mdn", "\"https://mdn.org/?q=%s\"").unwrap();
        let c = parse(&new).unwrap().0;
        assert_eq!(c.engines, [("mdn".to_string(), "https://mdn.org/?q=%s".to_string())]);
        assert!(set(&new, "search", "mdn").is_ok());
        let c = parse("[commands]\nnotes = [\"code\", \"x\"]").unwrap().0;
        assert_eq!(c.commands[0].run, ["code", "x"]);
        assert!(c.commands[0].hide);
        let c = parse("[commands]\nlamp = { run = [\"lamp\", \"%s\"], options = [\"on\"], default = \"toggle\" }")
            .unwrap()
            .0;
        assert!(c.commands[0].takes_argument() && !c.commands[0].requires_argument() && !c.commands[0].hide);
        for bad in
            ["x = []", "x = { help = \"no program\" }", "x = { run = \"id\" }", "x = { run = [\"id\"], typo = 1 }"]
        {
            assert_eq!(parse(&format!("[commands]\n{bad}")).unwrap().1.len(), 1, "{bad}");
        }
    }

    #[test]
    fn keeps_valid_settings_of_an_invalid_file() {
        let (c, bad) = parse("width = 600\nmargin = \"far\"\nfoo = 1").unwrap();
        assert_eq!((c.width, c.margin, bad.len()), (600, 26, 2));
        assert!(parse("width = = 3").unwrap_err().contains("line 1"));
    }

    #[test]
    fn user_chooses_who_answers() {
        let change = |text: &str, key: &str, value: &str| {
            let new = apply_changes(text, &[(key.into(), value.into())], true).unwrap().0;
            parse(&new).unwrap()
        };
        assert_eq!(change(TEMPLATE, "provider", "\"local\"").0.provider, Provider::Local);
        // Also in a file that was written before these settings existed.
        let old = "width = 500\n\n[commands]\n# mine\nx = [\"id\"]\n";
        let (c, bad) = change(old, "local.model", "\"llama3.2:3b\"");
        assert_eq!((c.local.model.as_str(), c.width, c.commands.len(), bad.len()), ("llama3.2:3b", 500, 1, 0));
        let (c, bad) = change(old, "provider", "\"claude\"");
        assert_eq!((c.provider, c.width, c.commands.len(), bad.len()), (Provider::Claude, 500, 1, 0));
    }

    #[test]
    fn protects_the_api_key() {
        for good in
            ["https://openrouter.ai/api/v1", "http://localhost:1234/v1", "http://127.0.0.1/v1", "http://[::1]:80/v1"]
        {
            assert!(is_endpoint_address(good, false), "{good}");
        }
        for bad in
            ["http://example.com/v1", "http://localhost.example.com/v1", "http://localhost@example.com/v1", "file:///x"]
        {
            assert!(!is_endpoint_address(bad, false), "{bad}");
        }
        assert!(is_endpoint_address("http://192.168.1.5:11434/v1", true));
    }

    #[test]
    fn finds_the_active_model() {
        let c = parse("provider = \"local\"\n[local]\nmodel = \"small\"").unwrap().0;
        assert_eq!((c.active_model(false), c.active_model(true)), ("small", "small"));
        let c = parse("provider = \"claude\"").unwrap().0;
        assert_eq!((c.active_model(false), c.active_model(true)), ("haiku", "sonnet"));
        let c = parse("[api]\nurl = \"https://api.anthropic.com/v1/messages\"").unwrap().0;
        assert_eq!((c.active_model(false), c.can_search_web()), ("haiku", true));
        let c = parse("[api]\nurl = \"https://api.openai.com/v1/chat/completions\"").unwrap().0;
        assert_eq!((c.active_model(false), c.can_search_web()), ("", false));
        assert_eq!((c.api.url.as_str(), c.recipient().as_str()), ("https://api.openai.com/v1", "api.openai.com"));
    }

    #[test]
    fn keeps_api_keys_out_of_the_file() {
        let (_, bad) = parse("[api]\nkey = \"sk-abc\"").unwrap();
        assert!(bad.len() == 1 && bad[0].contains(":key") && !bad[0].contains("sk-abc"));
    }

    #[test]
    fn parses_replies() {
        let r = from_reply("@set width = 600\n@set engines.a = \"https://a.pl/?q=%s\"\nDone").unwrap();
        assert_eq!(r[0], ("width".into(), "600".into()));
        assert_eq!(r[1].1, "\"https://a.pl/?q=%s\"");
        assert!(from_reply("@open https://a.pl").is_none() && from_reply("text\n@set width = 1").is_none());
    }
}
