//! User configuration, stored in `~/.config/quip/config.toml`.
//!
//! All settings have defaults, so the file is optional.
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

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub search: String,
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

impl Default for Config {
    fn default() -> Self {
        Self {
            search: "g".into(),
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
    ("search", "default search engine for ?", "a name from the ? list"),
    ("model", "model for normal answers", "\"haiku\" (fast), \"sonnet\" or \"opus\" (slower, smarter)"),
    ("deep_model", "model for :deep", "\"haiku\", \"sonnet\" or \"opus\""),
    ("language", "language :tr translates into when none is given", "the English name of a language"),
    ("keep_chat", "keep the conversation for ten minutes after closing, instead of starting afresh", "true or false"),
    ("width", "width of the bar", "360 to 900"),
    ("margin", "distance to the screen edges", "10 to 200"),
    ("font_size", "size of the text", "10 to 20"),
    ("max_height", "how much of the screen the card may fill, in percent", "20 to 90"),
];

const TEMPLATE: &str = r#"# Quip's settings. Saved changes apply at once.
# You can also just ask Quip: "make the bar wider", "use duckduckgo".

# Default search engine for ? (any name from the ? list)
search = "g"

# Models: "haiku" is fast, "sonnet" and "opus" are slower and smarter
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
            "search" => item.as_str().filter(|s| known_engine(s, &c.engines)).map(|s| c.search = s.into()).is_some(),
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
            let accepts = SETTINGS.iter().find(|(n, ..)| *n == key).map_or("a table", |s| s.2);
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
        .map_or("not set".into(), |v| v.as_str().map_or_else(|| v.clone().decorated("", "").to_string(), String::from))
}

/// Applies changes to the text of the file, preserving comments and formatting.
///
/// The value `default` resets a setting or removes a search engine.
fn apply_changes(text: &str, changes: &[(String, String)]) -> Result<(String, Vec<String>), String> {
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
            Some(("commands", _)) => return Err("Own commands can only be added by hand, with :config.".into()),
            _ => return Err(format!("There is no setting called {key}.")),
        };
        let before = display_value(table.get(name));
        let standard =
            TEMPLATE.parse::<DocumentMut>().ok().and_then(|t| t.get(name).filter(|_| !key.contains('.')).cloned());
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
    let path = ensure_file().map_err(|e| format!("Can't create the settings file: {e}"))?;
    let write = || -> std::io::Result<Result<Vec<String>, String>> {
        let text = std::fs::read_to_string(&path)?;
        let (new, said) = match apply_changes(&text, changes) {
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
        apply_changes(text, &[(key.into(), value.into())])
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
        assert_eq!(set(TEMPLATE, "search", "ddg").unwrap().1, ["search: g → ddg"]);
        assert_eq!(set("", "keep_chat", "true").unwrap().0, "keep_chat = true\n");
        assert_eq!(set(TEMPLATE, "width", "default").unwrap().1, ["width: 460 → 460"]);
        assert_eq!(set(&TEMPLATE.replace("width = 460", "width = 700"), "width", "default").unwrap().0, TEMPLATE);
    }

    #[test]
    fn rejects_invalid_changes() {
        for (k, v) in [
            ("width", "5000"),
            ("width", "wide"),
            ("model", "gpt"),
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
    fn parses_replies() {
        let r = from_reply("@set width = 600\n@set engines.a = \"https://a.pl/?q=%s\"\nDone").unwrap();
        assert_eq!(r[0], ("width".into(), "600".into()));
        assert_eq!(r[1].1, "\"https://a.pl/?q=%s\"");
        assert!(from_reply("@open https://a.pl").is_none() && from_reply("text\n@set width = 1").is_none());
    }
}
