//! The command table and the suggestions derived from it.
use crate::config::{self, CustomCommand, Provider};
use crate::fuzzy::{match_score, nearest};
use crate::mode::Mode;
use crate::web;

pub struct Command {
    pub mode: Mode,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub args: &'static str,
    pub help: &'static str,
    /// Whether the command can't run without an argument.
    pub requires_argument: bool,
    /// Suggested arguments.
    pub options: &'static [&'static str],
}

/// An argument description in square brackets marks it as optional.
const fn command(mode: Mode, name: &'static str, args: &'static str, help: &'static str) -> Command {
    let requires_argument = !args.is_empty() && args.as_bytes()[0] != b'[';
    Command { mode, name, aliases: &[], args, help, requires_argument, options: &[] }
}

const fn on_off(name: &'static str, help: &'static str) -> Command {
    Command {
        mode: SYSTEM,
        name,
        aliases: &[],
        args: "[on/off]",
        help,
        requires_argument: false,
        options: &["on", "off"],
    }
}

const SYSTEM: Mode = Mode::System;
const CONTROL: Mode = Mode::Control;

pub const COMMANDS: &[Command] = &[
    command(SYSTEM, "open", "name", "Start an app"),
    Command { aliases: &["volume"], ..command(SYSTEM, "vol", "[40, +5, -5]", "Volume") },
    command(SYSTEM, "mute", "", "Sound off or on"),
    command(SYSTEM, "brightness", "[40, +5, -5]", "Screen brightness"),
    Command { aliases: &["pause"], ..command(SYSTEM, "play", "", "Play or pause music") },
    command(SYSTEM, "next", "", "Next track"),
    Command { aliases: &["previous"], ..command(SYSTEM, "prev", "", "Previous track") },
    command(SYSTEM, "lock", "", "Lock the screen"),
    command(SYSTEM, "sleep", "", "Sleep"),
    Command { aliases: &["restart"], ..command(SYSTEM, "reboot", "", "Restart the computer") },
    Command { aliases: &["poweroff"], ..command(SYSTEM, "shutdown", "", "Switch the computer off") },
    command(SYSTEM, "logout", "", "End the session"),
    command(SYSTEM, "shot", "", "Screenshot, whole screen"),
    command(SYSTEM, "shotarea", "", "Screenshot, selected area"),
    command(SYSTEM, "rec", "", "Record the screen, or stop"),
    command(SYSTEM, "recarea", "", "Record an area, or stop"),
    command(SYSTEM, "pick", "", "Pick a colour and copy its code"),
    on_off("dnd", "Do not disturb"),
    on_off("game", "Game mode"),
    on_off("wifi", "Wi-Fi"),
    Command { aliases: &["bluetooth"], ..on_off("bt", "Bluetooth") },
    command(SYSTEM, "dark", "", "Dark colours"),
    command(SYSTEM, "light", "", "Light colours"),
    Command { aliases: &["wallpaper"], ..command(SYSTEM, "wall", "", "Random wallpaper") },
    Command { aliases: &["terminal"], ..command(SYSTEM, "term", "", "Terminal") },
    command(SYSTEM, "kill", "name", "Close a program"),
    Command { aliases: &["?"], ..command(CONTROL, "help", "[word]", "How I work, or find a command") },
    command(CONTROL, "new", "", "Forget the conversation"),
    command(CONTROL, "web", "question", "Answer from a web search"),
    command(CONTROL, "deep", "question", "Ask a stronger model"),
    command(CONTROL, "tr", "[language] text", "Translate"),
    command(CONTROL, "fix", "text", "Correct spelling and grammar"),
    command(CONTROL, "sum", "", "Summarise the clipboard"),
    command(CONTROL, "clip", "question", "Ask about the clipboard"),
    command(CONTROL, "copy", "", "Copy the last answer"),
    command(CONTROL, "copycode", "", "Copy the code in it"),
    command(CONTROL, "retry", "", "Ask the last question again"),
    command(CONTROL, "stop", "", "Stop the answer"),
    command(CONTROL, "full", "[question]", "Continue on claude.ai"),
    command(CONTROL, "pin", "", "Stay open, or stop staying open"),
    command(CONTROL, "history", "[word]", "Earlier questions"),
    command(CONTROL, "ai", "[name] [model]", "Choose who answers"),
    command(CONTROL, "key", "[delete]", "Save the API key from the clipboard"),
    command(CONTROL, "config", "", "Open the settings file"),
    command(CONTROL, "reload", "", "Reload the settings"),
    command(CONTROL, "quit", "", "Stop Quip"),
];

/// A suggestion.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub mode: Mode,
    /// The input this suggestion stands for: inserted by Tab, run by Enter.
    pub input: String,
    pub name: String,
    pub args: String,
    pub help: String,
    /// Whether Enter runs it. Otherwise Enter only completes the input.
    pub runnable: bool,
    /// Whether an argument can follow.
    pub takes_argument: bool,
    pub is_warning: bool,
}

/// Runtime data that suggestions are based on.
#[derive(Default)]
pub struct Context {
    pub apps: Vec<App>,
    pub programs: Vec<String>,
    /// Previous inputs including their prefix, newest last.
    pub history: Vec<String>,
}

#[derive(Clone)]
pub struct App {
    pub id: String,
    pub name: String,
}

pub fn find(mode: Mode, name: &str) -> Option<&'static Command> {
    let name = name.to_lowercase();
    COMMANDS.iter().find(|c| c.mode == mode && (c.name == name || c.aliases.contains(&name.as_str())))
}

/// Splits a line into the command name and its argument.
pub fn split(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    line.split_once(char::is_whitespace).map_or((line.trim(), ""), |(a, b)| (a, b.trim()))
}

pub fn closest_name(mode: Mode, name: &str) -> Option<&'static str> {
    nearest(name, COMMANDS.iter().filter(|c| c.mode == mode).map(|c| c.name))
}

fn command_row(c: &Command, rest: &str) -> Row {
    Row {
        mode: c.mode,
        input: if rest.is_empty() { c.name.into() } else { format!("{} {rest}", c.name) },
        name: c.name.into(),
        args: if rest.is_empty() { c.args.into() } else { rest.into() },
        help: c.help.into(),
        runnable: !c.requires_argument || !rest.is_empty(),
        takes_argument: !c.args.is_empty() && rest.is_empty(),
        is_warning: false,
    }
}

fn custom_row(c: &CustomCommand, rest: &str) -> Row {
    let args = match (c.takes_argument(), c.options.is_empty(), c.requires_argument()) {
        (false, ..) => String::new(),
        (_, true, _) => "text".into(),
        (_, _, true) => c.options.join("/"),
        _ => format!("[{}]", c.options.join("/")),
    };
    Row {
        mode: SYSTEM,
        input: format!("{} {rest}", c.name).trim().into(),
        name: c.name.clone(),
        takes_argument: !args.is_empty() && rest.is_empty(),
        args: if rest.is_empty() { args } else { rest.into() },
        help: if c.help.is_empty() { "custom command".into() } else { c.help.clone() },
        runnable: !c.requires_argument() || !rest.is_empty(),
        is_warning: false,
    }
}

/// Sorts matches by score and drops weak ones if there are good ones.
fn rank<T>(items: impl Iterator<Item = (usize, T)>) -> Vec<T> {
    let mut all: Vec<_> = items.collect();
    all.sort_by_key(|(score, _)| *score); // stable, so ties keep the table order
    if all.first().is_some_and(|(score, _)| *score < 30) {
        all.retain(|(score, _)| *score < 40);
    }
    all.into_iter().map(|(_, t)| t).collect()
}

/// Suggestions for a command whose argument comes from a list.
fn argument_rows<'a>(c: &Command, rest: &str, names: impl Iterator<Item = &'a str>, help: &str) -> Vec<Row> {
    rank(names.filter_map(|n| {
        match_score(rest, n).map(|s| {
            let row =
                Row { args: n.into(), help: help.into(), runnable: true, takes_argument: false, ..command_row(c, n) };
            (s, row)
        })
    }))
}

/// Suggestions for `:ai`. A model may follow the name.
fn providers(c: &Command, rest: &str) -> Vec<Row> {
    let (name, model) = split(rest);
    if !model.is_empty() {
        return vec![command_row(c, rest)];
    }
    let mut rows = rank(Provider::ALL.into_iter().filter_map(|p| {
        let row = Row { help: p.description().into(), takes_argument: false, ..command_row(c, p.name()) };
        Some((match_score(name, p.name())?, row))
    }));
    if name.is_empty() {
        rows.insert(0, Row { help: "Show who answers now".into(), args: String::new(), ..command_row(c, "") });
    }
    rows
}

pub fn suggest(mode: Mode, line: &str, context: &Context) -> Vec<Row> {
    let (word, rest) = split(line);
    let spaced = line.trim_start().contains(char::is_whitespace);
    match mode {
        Mode::Ask | Mode::Calc | Mode::Shell => vec![],
        Mode::Search => {
            let row = |key: &str, words: &str, help: &str, takes_argument: bool| Row {
                mode,
                input: format!("{key} {words}").trim().into(),
                name: key.into(),
                args: if takes_argument { "words".into() } else { words.into() },
                help: help.into(),
                runnable: !takes_argument,
                takes_argument,
                is_warning: false,
            };
            let names = web::engines();
            let default = Some(web::default_engine()).filter(|name| !name.is_empty());
            let engines = || names.iter().map(|(k, n)| (k.as_str(), n.as_str())).chain([("url", "any address")]);
            if spaced
                && !rest.is_empty()
                && let Some((key, name)) = engines().find(|(k, _)| *k == word.to_lowercase())
            {
                return vec![row(key, rest, name, false)];
            }
            let mut rows = Vec::new();
            if !word.is_empty() {
                rows.push(Row {
                    mode,
                    input: line.trim().into(),
                    name: line.trim().into(),
                    help: default.unwrap_or_else(|| "choose an engine".into()),
                    runnable: true,
                    ..Row::default()
                });
            }
            if !spaced || rest.is_empty() {
                rows.extend(
                    engines()
                        .filter(|(k, n)| k.starts_with(word) || (word.len() > 1 && n.starts_with(word)))
                        .map(|(k, n)| row(k, "", n, true)),
                );
            }
            // Only the single word "help" is a command here. "help me move" is a search.
            if rest.is_empty() && "help".starts_with(&word.to_lowercase()) {
                rows.insert(if word.len() == 4 { 0 } else { rows.len() }, general_help());
            }
            // An exact engine name takes precedence over searching for that word.
            if engines().any(|(k, _)| k == word) && rows.len() > 1 {
                rows.swap(0, 1);
            }
            rows
        }
        Mode::System | Mode::Control => {
            let known = find(mode, word).filter(|_| spaced);
            if let Some(c) = known {
                match c.name {
                    "open" => return argument_rows(c, rest, context.apps.iter().map(|a| a.name.as_str()), "app"),
                    "kill" => return argument_rows(c, rest, context.programs.iter().map(String::as_str), "close it"),
                    "help" => return help(rest),
                    "history" => return history(rest, context),
                    "ai" => return providers(c, rest),
                    _ => {}
                }
                if !c.options.is_empty() {
                    let mut rows = argument_rows(c, rest, c.options.iter().copied(), c.help);
                    if rest.is_empty() && !c.requires_argument {
                        rows.insert(
                            0,
                            Row {
                                takes_argument: false,
                                help: "Switch".into(),
                                args: String::new(),
                                ..command_row(c, "")
                            },
                        );
                    }
                    return rows;
                }
                return vec![command_row(c, rest)];
            }
            let config = config::get();
            let custom = config.commands.iter().find(|c| mode == SYSTEM && spaced && c.name == word);
            if let Some(c) = custom.filter(|c| !c.options.is_empty()) {
                let mut rows = rank(c.options.iter().filter_map(|o| Some((match_score(rest, o)?, custom_row(c, o)))));
                if rest.is_empty() && !c.requires_argument() {
                    rows.insert(0, Row { takes_argument: false, args: String::new(), ..custom_row(c, "") });
                }
                return rows;
            }
            let commands = COMMANDS.iter().filter(|c| c.mode == mode).filter_map(|c| {
                let score = c
                    .aliases
                    .iter()
                    .filter_map(|n| match_score(word, n).map(|s| s + 1))
                    .chain(match_score(word, c.name))
                    .min()?;
                Some((score, command_row(c, rest)))
            });
            // Apps can be started without `open`.
            let apps = context.apps.iter().filter(|_| mode == SYSTEM && !word.is_empty()).filter_map(|a| {
                let row = Row {
                    mode,
                    input: format!("open {}", a.name),
                    name: a.name.clone(),
                    help: "app".into(),
                    runnable: true,
                    ..Row::default()
                };
                Some((match_score(line, &a.name)? + 2, row))
            });
            let custom = config
                .commands
                .iter()
                .filter(|_| mode == SYSTEM)
                .filter_map(|c| Some((match_score(word, &c.name)? + 1, custom_row(c, rest))));
            let mut rows = rank(commands.chain(custom).chain(apps));
            if mode == SYSTEM && word.eq_ignore_ascii_case("help") && rest.is_empty() {
                rows.insert(0, general_help());
            }
            rows
        }
    }
}

fn general_help() -> Row {
    Row {
        mode: CONTROL,
        input: "help".into(),
        name: "help".into(),
        help: "How I work".into(),
        runnable: true,
        ..Row::default()
    }
}

/// Commands matching a word, or all commands.
fn help(word: &str) -> Vec<Row> {
    let filter = word.to_lowercase();
    let mut rows: Vec<Row> = COMMANDS
        .iter()
        .filter(|c| {
            filter.is_empty() || match_score(&filter, c.name).is_some() || c.help.to_lowercase().contains(&filter)
        })
        .map(|c| Row { runnable: false, takes_argument: !c.args.is_empty(), ..command_row(c, "") })
        .collect();
    let config = config::get();
    let custom = config
        .commands
        .iter()
        .filter(|c| match_score(&filter, &c.name).is_some() || c.help.to_lowercase().contains(&filter));
    rows.extend(custom.map(|c| Row { runnable: false, ..custom_row(c, "") }));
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

fn history(word: &str, context: &Context) -> Vec<Row> {
    let word = word.to_lowercase();
    context
        .history
        .iter()
        .rev()
        .filter(|h| h.to_lowercase().contains(&word))
        .map(|h| {
            let (mode, text) = Mode::split(h);
            Row { mode, input: text.into(), name: text.replace('\n', " "), ..Row::default() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        let app = |n: &str| App { id: format!("{n}.desktop"), name: n.into() };
        Context {
            apps: vec![app("Firefox"), app("Visual Studio Code"), app("Volume Control")],
            programs: vec!["foot".into(), "firefox".into()],
            history: vec!["first".into(), "/vol 40".into(), ":web miata news".into()],
        }
    }

    fn first(mode: Mode, line: &str) -> String {
        suggest(mode, line, &context()).first().map(|r| r.input.clone()).unwrap_or_default()
    }

    #[test]
    fn matches_prefixes_and_typos() {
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
            ("dnd", "dnd"),
            ("dnd of", "dnd off"),
            ("bluetooth off", "bt off"),
        ] {
            assert_eq!(first(SYSTEM, typed), wanted, "{typed}");
        }
        assert_eq!(first(SYSTEM, "qqqq"), "");
        assert_eq!(closest_name(SYSTEM, "lokc"), Some("lock"));
    }

    #[test]
    fn missing_arguments_are_not_runnable() {
        let row = |l| suggest(SYSTEM, l, &context()).remove(0);
        assert!(!row("open").runnable && row("open").takes_argument);
        assert!(row("vol").runnable);
        assert!(!row("kill").runnable);
    }

    #[test]
    fn suggests_custom_commands() {
        let lamp = CustomCommand {
            name: "lamp".into(),
            run: vec!["lamp".into(), "%s".into()],
            options: vec!["on".into(), "off".into()],
            ..CustomCommand::default()
        };
        config::replace(config::Config { commands: vec![lamp], ..config::Config::default() });
        let rows = suggest(SYSTEM, "la", &context());
        assert!(rows[0].input == "lamp" && !rows[0].runnable && rows[0].args == "on/off");
        assert_eq!(first(SYSTEM, "lamp of"), "lamp off");
        assert!(help("lamp").iter().any(|r| r.name == "lamp"));
    }

    #[test]
    fn suggests_search_engines() {
        assert_eq!(first(Mode::Search, "cats"), "cats");
        assert_eq!(first(Mode::Search, "yt miata"), "yt miata");
        assert_eq!(first(Mode::Search, "yt"), "yt");
        assert_eq!(suggest(Mode::Search, "yt miata", &context())[0].help, "youtube");
    }

    #[test]
    fn lists_help_and_history() {
        let row = &suggest(Mode::Search, "help", &context())[0];
        assert!(*row == general_help() && suggest(SYSTEM, "help", &context())[0] == *row);
        assert!(suggest(Mode::Search, "help me move", &context()).iter().all(|r| r.mode == Mode::Search));
        assert!(suggest(CONTROL, "help ", &context()).len() > 40);
        assert!(suggest(CONTROL, "help wallpaper", &context()).iter().any(|r| r.name == "wall"));
        let h = suggest(CONTROL, "history ", &context());
        assert_eq!((h[0].mode, h[0].input.as_str()), (CONTROL, "web miata news"));
        assert_eq!((h[1].mode, h[1].input.as_str()), (SYSTEM, "vol 40"));
    }

    #[test]
    fn names_are_unique() {
        for (i, c) in COMMANDS.iter().enumerate() {
            assert!(COMMANDS[..i].iter().all(|d| d.mode != c.mode || d.name != c.name), "{}", c.name);
        }
    }
}
