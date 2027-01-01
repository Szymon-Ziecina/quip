//! The built-in guide and the assistant's system prompt.
//!
//! Command and setting descriptions are generated from the same tables the application uses.
use crate::api_key;
use crate::commands::COMMANDS;
use crate::config::{self, Provider, SETTINGS};
use crate::mode::Mode;
use crate::web;
use std::fmt::Write;

const BASE_PROMPT: &str = include_str!("../../assistant/system-prompt.txt");

/// Describes the application to the assistant.
const USAGE: &str = "\
# How you work

This is reference material for questions about you and for things the user wants done on the computer. You can't run \
any of these commands. When one fits, answer with a short sentence that says what to type, for example: Type `/vol 40` to \
set the volume. Only name commands listed here. Lines with @ are internal: never mention them. To change a \
setting, the user just asks you, as in \"use duckduckgo\".

A keyboard shortcut opens and closes the bar. The first character decides what happens:
- no prefix: a question for you. You answer, open a page, start a browser search, or change a setting
- `/` does something on the computer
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

/// The guide shown by `help`.
pub const GUIDE: &str = "\
I'm Quip. Type something and press Enter. The first character decides what happens:

- nothing: ask me, open a page, or change my settings
- `/` control the computer, start an app: `/vol 40`
- `?` search the web: `?yt cats`
- `=` calculate and convert: `=80 usd to pln`
- `$` run a shell command: `$ df -h`
- `:` control me and the chat: `:web`, `:tr`, `:pin`

**Keys:** Tab completes. Up and Down pick, or bring back earlier questions. Esc goes one step back.

**My settings:** just ask, like \"make the bar wider\" or \"open with ctrl alt q\", or type `:config`.

**Who answers:** `:ai` switches between a service with your API key, Claude Code and a local AI.

**Find a command:** type `:help` and a word, like `:help screen`. With only a space after it, you get all of them.
";

/// Explains how to set up an AI, if the chosen one can't be used yet.
pub fn setup_instructions() -> Option<String> {
    let c = config::get();
    if c.provider != Provider::Api {
        return None;
    }
    let has_url = !c.api.url.is_empty();
    describe_missing(has_url, !has_url || !c.active_model(false).is_empty(), has_url && api_key::load(&c.api).is_some())
}

fn describe_missing(has_url: bool, has_model: bool, has_key: bool) -> Option<String> {
    let mut steps = Vec::new();
    if !has_url {
        steps.push("Type `:config` and fill in the part below with your service and model, then save.");
    } else if !has_model {
        steps.push("Type `:config` and fill in `model` under `[api]`: the exact name from your service. Then save.");
    }
    if !has_key {
        steps.push("Copy your API key from the service's website, then type `:key` here. I never show it.");
    }
    if steps.is_empty() {
        return None;
    }
    let list: String = steps.iter().enumerate().map(|(i, step)| format!("{}. {step}\n", i + 1)).collect();
    let title = if steps.len() == 1 {
        "**Almost there.** One step is left before I can answer:"
    } else {
        "**I need an AI before I can answer.** To set it up:"
    };
    let example = if has_url { "" } else { SETUP_EXAMPLE };
    Some(format!(
        "{title}\n\n{list}\n{example}\
         **No API key?** Type `:ai claude` to use Claude Code, or `:ai local` for an AI on this computer.\n\n\
         Everything else already works. Type `help` to see it."
    ))
}

const SETUP_EXAMPLE: &str = "\
```
[api]
url = \"https://api.anthropic.com/v1\"
model = \"haiku\"
```

This is for Claude. For OpenAI, the address is `https://api.openai.com/v1`. Other OpenAI-compatible services work too.

";

/// Combines the base prompt with a description of all commands and current settings.
pub fn system_prompt() -> String {
    let c = config::get();
    let mut out = format!("{}\n\n{USAGE}", BASE_PROMPT.trim());
    for (mode, title) in [(Mode::System, "System commands"), (Mode::Control, "Quip commands")] {
        let _ = writeln!(out, "\n{title}:");
        for x in COMMANDS.iter().filter(|x| x.mode == mode) {
            let args = if x.args.is_empty() { String::new() } else { format!(" {}", x.args) };
            let _ = writeln!(out, "{}{}{args}: {}", mode.symbol(), x.name, x.help);
        }
        if mode == Mode::System {
            out += "/ and the name of any installed app starts it. /reboot, /shutdown, /logout and /kill ask for a second Enter.\n";
            for custom in &c.commands {
                let help = if custom.help.is_empty() { "the user's own command" } else { &custom.help };
                let options =
                    if custom.options.is_empty() { String::new() } else { format!(" [{}]", custom.options.join("/")) };
                let _ = writeln!(out, "/{}{options}: {help}", custom.name);
            }
        }
    }
    let engines: Vec<String> = web::engines().into_iter().map(|(k, n)| format!("?{k} ({n})")).collect();
    let _ = writeln!(out, "\nSearch engines: {}, ?url (opens an address)", engines.join(", "));
    out += "\nYour settings, for @set, with their present values:\n";
    let now = |key: &str| match key {
        "key" => c.key.clone(),
        "search" if c.search.is_empty() => "(not chosen: the user picks one from a list at the first search)".into(),
        "search" => c.search.clone(),
        "model" => c.model.clone(),
        "deep_model" => c.deep_model.clone(),
        "language" => c.language.clone(),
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
    let model = Some(c.active_model(false)).filter(|m| !m.is_empty()).unwrap_or("its first model");
    let _ = writeln!(
        out,
        "You answer through: {} ({model}). You can't change this with @set. The user can, with `:ai` and a name:",
        if c.provider == Provider::Api { c.api.host() } else { c.provider.description() }
    );
    for provider in Provider::ALL {
        let _ = writeln!(out, "- `:ai {}`: {}", provider.name(), provider.description());
    }
    out +=
        "A model can follow the name. `:key` saves an API key from the clipboard. Never ask for a key in the chat.\n";
    out += "engines.NAME: an extra search engine, a web address with %s where the words go\n\
            The file is ~/.config/quip/config.toml, `:config` opens it. Custom `/` commands can only be added there by the \
            user, under [commands], as a program and its arguments: notes = [\"code\", \"/home/me/notes\"]. Saving is enough.\n\
            Colours follow the wallpaper and can't be set. Nothing else about you can be changed.\n";
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn explains_only_what_is_missing() {
        let text = |url, model, key| super::describe_missing(url, model, key).unwrap_or_default();
        let all = text(false, true, false);
        assert!(all.contains("1. Type `:config`") && all.contains("2. Copy your API key"));
        assert!(text(true, true, false).contains("1. Copy your API key"));
        let model = text(true, false, true);
        assert!(model.contains("exact name") && !model.contains("Copy"));
        assert_eq!(text(true, true, true), "");
    }

    #[test]
    fn covers_everything() {
        let p = super::system_prompt();
        for c in super::COMMANDS {
            assert!(p.contains(&format!("{}{}", c.mode.symbol(), c.name)), "{}", c.name);
        }
        for (key, ..) in super::SETTINGS {
            assert!(p.contains(&format!("\n{key} = ")) && !p.contains(&format!("\n{key} = :")), "{key}");
        }
    }
}
