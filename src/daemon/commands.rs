//! Every command, and what the list above the input shows for a half-typed line.
use crate::config;
use crate::matching::{fit, nearest};
use crate::prefix::Mode;
use crate::web;

pub struct Command {
    pub mode: Mode,
    pub name: &'static str,
    pub also: &'static [&'static str],
    pub args: &'static str,
    pub help: &'static str,
    /// Does nothing without its argument.
    pub needs: bool,
    /// Arguments worth offering.
    pub options: &'static [&'static str],
}

const fn c(mode: Mode, name: &'static str, args: &'static str, help: &'static str) -> Command {
    let needs = !args.is_empty() && args.as_bytes()[0] != b'[';
    Command { mode, name, also: &[], args, help, needs, options: &[] }
}

const fn on_off(name: &'static str, help: &'static str) -> Command {
    Command { mode: L, name, also: &[], args: "[on/off]", help, needs: false, options: &["on", "off"] }
}

const L: Mode = Mode::Laptop;
const Q: Mode = Mode::Quip;

pub const COMMANDS: &[Command] = &[
    c(L, "open", "name", "Start an app"),
    Command { also: &["volume"], ..c(L, "vol", "[40, +5, -5]", "Volume") },
    c(L, "mute", "", "Sound off or on"),
    c(L, "brightness", "[40, +5, -5]", "Screen brightness"),
    Command { also: &["pause"], ..c(L, "play", "", "Play or pause music") },
    c(L, "next", "", "Next track"),
    Command { also: &["previous"], ..c(L, "prev", "", "Previous track") },
    c(L, "lock", "", "Lock the screen"),
    c(L, "sleep", "", "Sleep"),
    Command { also: &["restart"], ..c(L, "reboot", "", "Restart the laptop") },
    Command { also: &["poweroff"], ..c(L, "shutdown", "", "Switch the laptop off") },
    c(L, "logout", "", "End the session"),
    c(L, "shot", "", "Screenshot, whole screen"),
    c(L, "shotarea", "", "Screenshot, selected area"),
    c(L, "rec", "", "Record the screen, or stop"),
    c(L, "recarea", "", "Record an area, or stop"),
    c(L, "pick", "", "Pick a colour and copy its code"),
    on_off("awake", "No automatic sleep"),
    on_off("touch", "Touchscreen"),
    on_off("phone", "Phone alerts from Claude Code"),
    c(L, "ring", "", "Ring the phone"),
    c(L, "send", "", "Send the clipboard to the phone"),
    Command { options: &["70", "90", "100"], ..c(L, "battery", "70, 90 or 100", "Battery charge limit") },
    on_off("dnd", "Do not disturb"),
    on_off("game", "Game mode"),
    on_off("wifi", "Wi-Fi"),
    Command { also: &["bluetooth"], ..on_off("bt", "Bluetooth") },
    c(L, "dark", "", "Dark colours"),
    c(L, "light", "", "Light colours"),
    Command { also: &["wallpaper"], ..c(L, "wall", "", "Random wallpaper") },
    c(L, "claude", "", "The full Claude app"),
    Command { also: &["terminal"], ..c(L, "term", "", "Terminal") },
    c(L, "kill", "name", "Close a program"),
    Command { also: &["?"], ..c(Q, "help", "[word]", "How I work, or find a command") },
    c(Q, "new", "", "Forget the conversation"),
    c(Q, "web", "question", "Answer from a web search"),
    c(Q, "deep", "question", "Ask a stronger model"),
    c(Q, "tr", "[language] text", "Translate"),
    c(Q, "fix", "text", "Correct spelling and grammar"),
    c(Q, "sum", "", "Summarise the clipboard"),
    c(Q, "clip", "question", "Ask about the clipboard"),
    c(Q, "copy", "", "Copy the last answer"),
    c(Q, "copycode", "", "Copy the code in it"),
    c(Q, "retry", "", "Ask the last question again"),
    c(Q, "stop", "", "Stop the answer"),
    c(Q, "full", "[question]", "Continue on claude.ai"),
    c(Q, "pin", "", "Stay open, or stop staying open"),
    c(Q, "history", "[word]", "Earlier questions"),
    c(Q, "config", "", "Open the settings file"),
    c(Q, "reload", "", "Reload the settings"),
    c(Q, "quit", "", "Stop Quip"),
];

/// One line of the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub mode: Mode,
    /// What the input becomes on Tab, and what runs on Enter.
    pub fill: String,
    pub name: String,
    pub args: String,
    pub help: String,
    /// Enter runs it. Otherwise Enter only fills it in, like Tab.
    pub ready: bool,
    /// Tab adds a space for an argument.
    pub more: bool,
    pub alert: bool,
}

/// Things that differ per computer and moment.
#[derive(Default)]
pub struct World {
    pub apps: Vec<App>,
    pub programs: Vec<String>,
    /// Newest last, with their prefix.
    pub history: Vec<String>,
}

#[derive(Clone)]
pub struct App {
    pub id: String,
    pub name: String,
}

pub fn find(mode: Mode, name: &str) -> Option<&'static Command> {
    let name = name.to_lowercase();
    COMMANDS.iter().find(|c| c.mode == mode && (c.name == name || c.also.contains(&name.as_str())))
}

pub fn split(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    line.split_once(char::is_whitespace).map_or((line.trim(), ""), |(a, b)| (a, b.trim()))
}

pub fn closest(mode: Mode, name: &str) -> Option<&'static str> {
    nearest(name, COMMANDS.iter().filter(|c| c.mode == mode).map(|c| c.name))
}

fn command_row(c: &Command, rest: &str) -> Row {
    Row {
        mode: c.mode,
        fill: if rest.is_empty() { c.name.into() } else { format!("{} {rest}", c.name) },
        name: c.name.into(),
        args: if rest.is_empty() { c.args.into() } else { rest.into() },
        help: c.help.into(),
        ready: !c.needs || !rest.is_empty(),
        more: !c.args.is_empty() && rest.is_empty(),
        alert: false,
    }
}

fn best<T>(items: impl Iterator<Item = (usize, T)>) -> Vec<T> {
    let mut all: Vec<_> = items.collect();
    all.sort_by_key(|(score, _)| *score); // stable, so equals keep the order of the table
    // Guesses are only for when nothing really fits.
    if all.first().is_some_and(|(score, _)| *score < 30) {
        all.retain(|(score, _)| *score < 40);
    }
    all.into_iter().map(|(_, t)| t).collect()
}

/// `command` followed by one of `names`, for arguments that come from a list.
fn argument_rows<'a>(c: &Command, rest: &str, names: impl Iterator<Item = &'a str>, help: &str) -> Vec<Row> {
    best(names.filter_map(|n| {
        fit(rest, n).map(|s| {
            let row = Row { args: n.into(), help: help.into(), ready: true, more: false, ..command_row(c, n) };
            (s, row)
        })
    }))
}

pub fn suggest(mode: Mode, line: &str, world: &World) -> Vec<Row> {
    let (word, rest) = split(line);
    let spaced = line.trim_start().contains(char::is_whitespace);
    match mode {
        Mode::Ask | Mode::Calc | Mode::Shell => vec![],
        Mode::Search => {
            let row = |key: &str, words: &str, help: &str, more: bool| Row {
                mode,
                fill: format!("{key} {words}").trim().into(),
                name: key.into(),
                args: if more { "words".into() } else { words.into() },
                help: help.into(),
                ready: !more,
                more,
                alert: false,
            };
            let names = web::names();
            let engines = || names.iter().map(|(k, n)| (k.as_str(), n.as_str())).chain([("url", "any address")]);
            if spaced && !rest.is_empty() && let Some((key, name)) = engines().find(|(k, _)| *k == word.to_lowercase()) {
                return vec![row(key, rest, name, false)];
            }
            let mut rows = Vec::new();
            if !word.is_empty() {
                rows.push(Row { mode, fill: line.trim().into(), name: line.trim().into(), help: web::default_engine(), ready: true, ..Row::default() });
            }
            if !spaced || rest.is_empty() {
                rows.extend(engines().filter(|(k, n)| k.starts_with(word) || (word.len() > 1 && n.starts_with(word))).map(|(k, n)| row(k, "", n, true)));
            }
            // "help" works after every prefix. "help me move" is still a search.
            if rest.is_empty() && "help".starts_with(&word.to_lowercase()) {
                rows.insert(if word.len() == 4 { 0 } else { rows.len() }, general_help());
            }
            // An engine typed in full is meant as one.
            if engines().any(|(k, _)| k == word) && rows.len() > 1 {
                rows.swap(0, 1);
            }
            rows
        }
        Mode::Laptop | Mode::Quip => {
            let known = find(mode, word).filter(|_| spaced);
            if let Some(c) = known {
                match c.name {
                    "open" => return argument_rows(c, rest, world.apps.iter().map(|a| a.name.as_str()), "app"),
                    "kill" => return argument_rows(c, rest, world.programs.iter().map(String::as_str), "close it"),
                    "help" => return help(rest),
                    "history" => return history(rest, world),
                    _ => {}
                }
                if !c.options.is_empty() {
                    let mut rows = argument_rows(c, rest, c.options.iter().copied(), c.help);
                    if rest.is_empty() && !c.needs {
                        rows.insert(0, Row { more: false, help: "Switch".into(), args: String::new(), ..command_row(c, "") });
                    }
                    return rows;
                }
                return vec![command_row(c, rest)];
            }
            let commands = COMMANDS.iter().filter(|c| c.mode == mode).filter_map(|c| {
                let score = c.also.iter().filter_map(|n| fit(word, n).map(|s| s + 1)).chain(fit(word, c.name)).min()?;
                Some((score, command_row(c, rest)))
            });
            // `/firefox` alone starts it too.
            let apps = world.apps.iter().filter(|_| mode == L && !word.is_empty()).filter_map(|a| {
                let row = Row { mode, fill: format!("open {}", a.name), name: a.name.clone(), help: "app".into(), ready: true, ..Row::default() };
                Some((fit(line, &a.name)? + 2, row))
            });
            let config = config::get();
            let own = config.commands.iter().filter(|_| mode == L).filter_map(|(n, _)| {
                let fill = format!("{n} {rest}").trim().to_string();
                let row = Row { mode, fill, name: n.clone(), args: rest.into(), help: "your command".into(), ready: true, ..Row::default() };
                Some((fit(word, n)? + 1, row))
            });
            let mut rows = best(commands.chain(own).chain(apps));
            if mode == L && word.eq_ignore_ascii_case("help") && rest.is_empty() {
                rows.insert(0, general_help());
            }
            rows
        }
    }
}

fn general_help() -> Row {
    Row { mode: Q, fill: "help".into(), name: "help".into(), help: "How I work".into(), ready: true, ..Row::default() }
}

/// The commands that have to do with a word, or all of them.
fn help(word: &str) -> Vec<Row> {
    let filter = word.to_lowercase();
    let mut rows: Vec<Row> = COMMANDS
        .iter()
        .filter(|c| filter.is_empty() || fit(&filter, c.name).is_some() || c.help.to_lowercase().contains(&filter))
        .map(|c| Row { ready: false, more: !c.args.is_empty(), ..command_row(c, "") })
        .collect();
    for (mode, name, args, help) in [
        (Mode::Search, "", "words", "Search the web"),
        (Mode::Calc, "", "15% of 240", "Calculate and convert"),
        (Mode::Shell, "", "command", "Run in the shell"),
    ] {
        if help.to_lowercase().contains(&filter) {
            rows.push(Row { mode, name: name.into(), args: args.into(), help: help.into(), ..Row::default() });
        }
    }
    rows
}

fn history(word: &str, world: &World) -> Vec<Row> {
    let word = word.to_lowercase();
    world
        .history
        .iter()
        .rev()
        .filter(|h| h.to_lowercase().contains(&word))
        .map(|h| {
            let (mode, text) = Mode::split(h);
            Row { mode, fill: text.into(), name: text.replace('\n', " "), ..Row::default() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let app = |n: &str| App { id: format!("{n}.desktop"), name: n.into() };
        World {
            apps: vec![app("Firefox"), app("Visual Studio Code"), app("Volume Control")],
            programs: vec!["foot".into(), "firefox".into()],
            history: vec!["first".into(), "/vol 40".into(), ":web miata news".into()],
        }
    }

    fn first(mode: Mode, line: &str) -> String {
        suggest(mode, line, &world()).first().map(|r| r.fill.clone()).unwrap_or_default()
    }

    #[test]
    fn beginnings_and_typos() {
        for (typed, wanted) in [
            ("br 40", "brightness 40"),
            (" lock", "lock"),
            ("vol 40", "vol 40"),
            ("volume 40", "vol 40"),
            ("shutdwon", "shutdown"),
            ("firefox", "open Firefox"),
            ("visual stu", "open Visual Studio Code"),
            ("open fire", "open Firefox"),
            ("kill foo", "kill foot"),
            ("battery 9", "battery 90"),
            ("awake", "awake"),
            ("awake of", "awake off"),
            ("bluetooth off", "bt off"),
        ] {
            assert_eq!(first(L, typed), wanted, "{typed}");
        }
        assert_eq!(first(L, "qqqq"), "");
        assert_eq!(closest(L, "lokc"), Some("lock"));
    }

    #[test]
    fn missing_arguments_are_not_run() {
        let row = |l| suggest(L, l, &world()).remove(0);
        assert!(!row("battery").ready && row("battery").more);
        assert!(row("vol").ready);
        assert!(!row("kill").ready);
    }

    #[test]
    fn searching() {
        assert_eq!(first(Mode::Search, "cats"), "cats");
        assert_eq!(first(Mode::Search, "yt miata"), "yt miata");
        assert_eq!(first(Mode::Search, "yt"), "yt");
        assert_eq!(suggest(Mode::Search, "yt miata", &world())[0].help, "youtube");
    }

    #[test]
    fn help_and_history() {
        let row = &suggest(Mode::Search, "help", &world())[0];
        assert!(*row == general_help() && suggest(L, "help", &world())[0] == *row);
        assert!(suggest(Mode::Search, "help me move", &world()).iter().all(|r| r.mode == Mode::Search));
        assert!(suggest(Q, "help ", &world()).len() > 45);
        assert!(suggest(Q, "help wallpaper", &world()).iter().any(|r| r.name == "wall"));
        let h = suggest(Q, "history ", &world());
        assert_eq!((h[0].mode, h[0].fill.as_str()), (Q, "web miata news"));
        assert_eq!((h[1].mode, h[1].fill.as_str()), (L, "vol 40"));
    }

    #[test]
    fn names_are_unique() {
        for (i, c) in COMMANDS.iter().enumerate() {
            assert!(COMMANDS[..i].iter().all(|d| d.mode != c.mode || d.name != c.name), "{}", c.name);
        }
    }
}
