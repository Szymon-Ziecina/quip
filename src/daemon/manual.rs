//! What the assistant knows about Quip itself. Made from the same tables Quip runs on, so it is never out of date.
use crate::commands::COMMANDS;
use crate::config::{self, SETTINGS};
use crate::prefix::Mode;
use crate::web;
use std::fmt::Write;

const PROMPT: &str = include_str!("../../assistant/system-prompt.txt");

const HOW: &str = "\
# How you work

This is reference material for questions about you and for things the person wants done on the laptop. You can't run \
any of these commands. When one fits, answer with a short sentence that says what to type, for example: Type `/vol 40` to \
set the volume. Only name commands listed here. Lines with @ are internal: never mention them. To change a \
setting, the person just asks you, as in \"use duckduckgo\".

The Copilot key opens and closes the bar. The first character decides what happens:
- no prefix: a question for you. You answer, open a page, start a browser search, or change a setting
- `/` does something on the laptop
- `:` controls you and the conversation
- `help` and Enter, also after any prefix, shows a short guide. `:help` and a word finds a command, as in `:help sound`
- `?words` searches the web right away. A name in front picks the engine: `?yt cats`
- `=` calculates and converts while typing, Enter copies: `=15% of 240`, `=80 usd to pln`
- `$` runs a shell command in the home folder and shows its output, for at most 30 seconds
- `\\` in front asks you about something that starts with one of these characters
A list with suggestions appears while typing. It forgives typos and unique beginnings are enough (`/br 40`).

Keys: Enter sends or runs. Tab completes. Up and Down pick from the list, or bring back earlier questions when the input \
is empty. Shift+Enter makes a new line. Esc goes one step back: leaves a prefix, stops an answer, shrinks to the bar, \
closes. Backspace at the start leaves a prefix and keeps the text. Ctrl+C copies the answer, Ctrl+L starts a new \
conversation, Page Up and Page Down scroll. Clicking elsewhere closes the bar, unless `:pin` is on.
";

/// What `help` shows.
pub const GUIDE: &str = "\
I'm Quip. Type something and press Enter. The first character decides what happens:

- nothing: ask me, open a page, or change my settings
- `/` control the laptop, start an app: `/vol 40`
- `?` search the web: `?yt cats`
- `=` calculate and convert: `=80 usd to pln`
- `$` run a shell command: `$ df -h`
- `:` control me and the chat: `:web`, `:tr`, `:pin`

**Keys:** Tab completes. Up and Down pick, or bring back earlier questions. Esc goes one step back.

**My settings:** just ask, like \"make the bar wider\", or type `:config`.

**Find a command:** type `:help` and a word, like `:help screen`. With only a space after it, you get all of them.
";

pub fn system_prompt() -> String {
    let c = config::get();
    let mut out = format!("{}\n\n{HOW}", PROMPT.trim());
    for (mode, title) in [(Mode::Laptop, "Laptop commands"), (Mode::Quip, "Quip commands")] {
        let _ = writeln!(out, "\n{title}:");
        for x in COMMANDS.iter().filter(|x| x.mode == mode) {
            let args = if x.args.is_empty() { String::new() } else { format!(" {}", x.args) };
            let _ = writeln!(out, "{}{}{args}: {}", mode.sign(), x.name, x.help);
        }
        if mode == Mode::Laptop {
            out += "/ and the name of any installed app starts it. /reboot, /shutdown, /logout and /kill ask for a second Enter.\n";
            for (name, _) in &c.commands {
                let _ = writeln!(out, "/{name}: the person's own command");
            }
        }
    }
    let engines: Vec<String> = web::names().into_iter().map(|(k, n)| format!("?{k} ({n})")).collect();
    let _ = writeln!(out, "\nSearch engines: {}, ?url (opens an address)", engines.join(", "));
    out += "\nYour settings, for @set, with their present values:\n";
    let now = |key: &str| match key {
        "search" => c.search.clone(),
        "model" => c.model.clone(),
        "deep_model" => c.deep_model.clone(),
        "keep_chat" => c.keep_chat.to_string(),
        "width" => c.width.to_string(),
        "margin" => c.margin.to_string(),
        "font_size" => c.font_size.to_string(),
        "max_height" => c.max_height.to_string(),
        _ => String::new(),
    };
    for (key, what, accepts) in SETTINGS {
        let _ = writeln!(out, "{key} = {}: {what}. Accepts {accepts}", now(key));
    }
    out += "engines.NAME: an extra search engine, a web address with %s where the words go\n\
            The file is ~/.config/quip/config.toml, `:config` opens it. Own `/` commands can only be added there by the \
            person, under [commands], as a program and its arguments: notes = [\"code\", \"/home/me/notes\"]. Saving is enough.\n\
            Colours follow the wallpaper and can't be set. Nothing else about you can be changed.\n";
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn covers_everything() {
        let p = super::system_prompt();
        for c in super::COMMANDS {
            assert!(p.contains(&format!("{}{}", c.mode.sign(), c.name)), "{}", c.name);
        }
        for (key, ..) in super::SETTINGS {
            assert!(p.contains(&format!("\n{key} = ")) && !p.contains(&format!("\n{key} = :")), "{key}");
        }
    }
}
