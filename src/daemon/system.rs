//! System commands (`/`).
//!
//! Programs are started with an argument list. User input must never be passed to a shell here.
use crate::commands::{App, Context};
use crate::config::{self, CustomCommand};
use gtk4::prelude::*;
use gtk4::{gio, glib};
use std::ffi::OsStr;

/// Describes how to run a command and report its result.
#[derive(Debug, Default)]
pub struct Action {
    pub command: Vec<String>,
    /// Shown on success. `{}` is replaced by the output of `status_command`.
    pub success_message: String,
    /// Queries the new state after the command has run.
    pub status_command: Vec<String>,
    /// Hide the bar before running the command.
    pub hide_first: bool,
    /// Requires a second Enter.
    pub needs_confirmation: bool,
    /// Shown on failure instead of the program's error output, unless empty.
    pub failure_message: String,
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

fn sh(script: &str) -> Vec<String> {
    vec!["sh".into(), "-c".into(), script.into()]
}

/// Parses `40`, `+5` or `-5` into a sign and a number, limited to 100.
fn parse_level(text: &str) -> Result<(Option<char>, u32), String> {
    let t = text.trim().trim_end_matches('%');
    let sign = t.chars().next().filter(|c| matches!(c, '+' | '-'));
    let number = t.trim_start_matches(['+', '-']);
    let wrong = || format!("\"{text}\" isn't a level. Try 40, +5 or -5.");
    if number.is_empty() || t.len() - number.len() > 1 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(wrong());
    }
    Ok((sign, number.parse::<u32>().map_err(|_| wrong())?.min(100)))
}

/// Parses `on`, `off` or an empty string (toggle).
fn parse_switch(rest: &str) -> Result<Option<bool>, String> {
    match rest {
        "" => Ok(None),
        "on" => Ok(Some(true)),
        "off" => Ok(Some(false)),
        _ => Err("Only on, off or nothing (to switch over).".into()),
    }
}

pub fn action_for(name: &str, rest: &str) -> Result<Action, String> {
    let show = |line: &str, message: &str| Action {
        command: words(line),
        success_message: message.into(),
        ..Action::default()
    };
    let hidden = |line: &str| Action { command: words(line), hide_first: true, ..Action::default() };
    let confirmed = |line: &str| Action { needs_confirmation: true, ..hidden(line) };
    let caelestia = |target: &str, [toggle, on, off]: [&str; 3], get: &str, what: &str| -> Result<Action, String> {
        let function = match parse_switch(rest)? {
            None => toggle,
            Some(true) => on,
            Some(false) => off,
        };
        Ok(Action {
            status_command: words(&format!("caelestia shell {target} {get}")),
            ..show(&format!("caelestia shell {target} {function}"), &format!("{what} {{}}"))
        })
    };
    let ask_volume = "wpctl get-volume @DEFAULT_AUDIO_SINK@";
    let ask_brightness = "caelestia shell brightness get";
    Ok(match name {
        "vol" if rest.is_empty() => {
            Action { status_command: words(ask_volume), success_message: "volume {}".into(), ..Action::default() }
        }
        "vol" => {
            let (sign, n) = parse_level(rest)?;
            let to = match sign {
                None => format!("{n}%"),
                Some(s) => format!("{n}%{s}"),
            };
            Action {
                status_command: words(ask_volume),
                ..show(&format!("wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ {to}"), "volume {}")
            }
        }
        "mute" => Action {
            status_command: words(ask_volume),
            ..show("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle", "volume {}")
        },
        "brightness" if rest.is_empty() => Action {
            status_command: words(ask_brightness),
            success_message: "brightness {}".into(),
            ..Action::default()
        },
        "brightness" => {
            let to = match parse_level(rest)? {
                (None, n) => format!("{}%", n.max(1)), // 0 would turn the screen black
                (Some('+'), n) => format!("+{n}%"),
                (_, n) => format!("{n}%-"),
            };
            Action {
                status_command: words(ask_brightness),
                ..show(&format!("caelestia shell brightness set {to}"), "brightness {}")
            }
        }
        "play" => show("caelestia shell mpris playPause", "play / pause"),
        "next" => show("caelestia shell mpris next", "next track"),
        "prev" => show("caelestia shell mpris previous", "previous track"),
        "lock" => hidden("caelestia shell lock lock"),
        "sleep" => hidden("systemctl suspend-then-hibernate"),
        "reboot" => confirmed("systemctl reboot"),
        "shutdown" => confirmed("systemctl poweroff"),
        "logout" => confirmed("uwsm stop"),
        "dnd" => caelestia("notifs", ["toggleDnd", "enableDnd", "disableDnd"], "isDndEnabled", "do not disturb")?,
        "game" => caelestia("gameMode", ["toggle", "enable", "disable"], "isEnabled", "game mode")?,
        "wifi" => Action {
            command: match parse_switch(rest)? {
                None => sh("[ \"$(nmcli radio wifi)\" = enabled ] && w=off || w=on; exec nmcli radio wifi $w"),
                Some(on) => words(if on { "nmcli radio wifi on" } else { "nmcli radio wifi off" }),
            },
            status_command: words("nmcli radio wifi"),
            success_message: "Wi-Fi {}".into(),
            ..Action::default()
        },
        "bt" => Action {
            command: match parse_switch(rest)? {
                None => sh("bluetoothctl show | grep -q 'Powered: yes' && w=off || w=on; exec bluetoothctl power $w"),
                Some(on) => words(if on { "bluetoothctl power on" } else { "bluetoothctl power off" }),
            },
            status_command: sh("bluetoothctl show | grep -q 'Powered: yes' && echo on || echo off"),
            success_message: "Bluetooth {}".into(),
            ..Action::default()
        },
        "shot" => hidden("caelestia screenshot"),
        "shotarea" => hidden("caelestia shell picker openFreeze"),
        "rec" => hidden("caelestia record"),
        "recarea" => hidden("caelestia record -r"),
        "pick" => hidden("hyprpicker -a"),
        "dark" => show("caelestia scheme set -m dark", "dark colours"),
        "light" => show("caelestia scheme set -m light", "light colours"),
        "wall" => show("caelestia wallpaper -r", "new wallpaper"),
        "term" => show("gtk-launch foot", "terminal"),
        _ => match config::get().commands.iter().find(|c| c.name == name) {
            Some(custom) => custom_action(custom, rest)?,
            None => return Err(format!("There is no /{name}.")),
        },
    })
}

/// Inserts the argument into a custom command and expands `~/`.
fn expand(command: &[String], argument: &str) -> Vec<String> {
    command
        .iter()
        .map(|word| match word.strip_prefix("~/") {
            Some(path) => glib::home_dir().join(path).to_string_lossy().into_owned(),
            None => word.clone(),
        })
        .map(|word| word.replace("%s", argument))
        .collect()
}

fn custom_action(custom: &CustomCommand, rest: &str) -> Result<Action, String> {
    let argument = if rest.is_empty() { custom.default.as_str() } else { rest };
    if !rest.is_empty() && !custom.options.is_empty() && !custom.options.iter().any(|o| o == rest) {
        return Err(format!("/{} accepts {}.", custom.name, custom.options.join(", ")));
    }
    let success_message = match (custom.status.is_empty(), rest.is_empty()) {
        (false, _) => format!("{} {{}}", custom.name),
        (true, false) => format!("{} {rest}", custom.name),
        (true, true) => format!("{}: done", custom.name),
    };
    Ok(Action {
        command: expand(&custom.run, argument),
        status_command: expand(&custom.status, argument),
        success_message,
        failure_message: custom.error.clone(),
        hide_first: custom.hide,
        ..Action::default()
    })
}

/// Formats command output for display: "Volume: 0.62 [MUTED]" becomes "62%, muted", and "true" becomes "on".
pub fn format_status(answer: &str) -> String {
    let a = answer.trim();
    match a {
        "true" | "enabled" | "1" => return "on".into(),
        "false" | "disabled" | "0" => return "off".into(),
        _ => {}
    }
    match a.split_whitespace().find_map(|w| w.parse::<f64>().ok()) {
        Some(n) => format!("{:.0}%{}", n * 100.0, if a.contains("MUTED") { ", muted" } else { "" }),
        None => a.into(),
    }
}

/// Starts a program without waiting for it.
pub fn spawn(args: &[String]) -> bool {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    gio::Subprocess::newv(&args, gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE).is_ok()
}

/// Runs a program to completion. Returns its output, or the last line of its error output.
pub async fn run(args: &[String]) -> Result<String, String> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    let process = gio::Subprocess::newv(&args, flags).map_err(|e| e.message().to_string())?;
    let (out, err) = process.communicate_utf8_future(None).await.map_err(|e| e.message().to_string())?;
    let text = |t: Option<glib::GString>| t.map(|t| t.trim().to_string()).unwrap_or_default();
    let (out, err) = (text(out), text(err));
    if process.is_successful() {
        return Ok(out);
    }
    let said = if err.is_empty() { out } else { err };
    Err(said.lines().last().unwrap_or("").into())
}

pub fn installed_apps() -> Vec<App> {
    let mut apps: Vec<App> = gio::AppInfo::all()
        .into_iter()
        .filter(|a| a.should_show())
        .filter_map(|a| Some(App { id: a.id()?.into(), name: a.display_name().into() }))
        .collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps.dedup_by(|a, b| a.name == b.name);
    apps
}

/// Processes that must not be offered by `/kill`, because the session depends on them.
const PROTECTED: &[&str] = &[
    "systemd",
    "(sd-pam)",
    "Hyprland",
    "start-hyprland",
    "uwsm",
    "quip-daemon",
    "qs",
    "quickshell",
    "dbus-broker",
    "dbus-broker-lau",
    "dbus-daemon",
    "pipewire",
    "pipewire-pulse",
    "wireplumber",
    "Xwayland",
    "sudo",
    "login",
];

fn processes() -> Vec<(u32, String)> {
    use std::os::unix::fs::MetadataExt;
    let Ok(me) = std::fs::metadata("/proc/self").map(|m| m.uid()) else { return vec![] };
    let Ok(dir) = std::fs::read_dir("/proc") else { return vec![] };
    dir.flatten()
        .filter_map(|e| {
            let pid = e.file_name().to_str()?.parse().ok()?;
            if e.metadata().ok()?.uid() != me {
                return None;
            }
            let name = std::fs::read_to_string(e.path().join("comm")).ok()?.trim().to_string();
            (!PROTECTED.contains(&name.as_str())).then_some((pid, name))
        })
        .collect()
}

pub fn running_programs() -> Vec<String> {
    let mut names: Vec<String> = processes().into_iter().map(|(_, n)| n).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

pub fn terminate(name: &str) -> Option<Action> {
    let pids: Vec<String> = processes().into_iter().filter(|(_, n)| n == name).map(|(p, _)| p.to_string()).collect();
    if pids.is_empty() {
        return None;
    }
    let run = ["kill", "-TERM", "--"].map(String::from).into_iter().chain(pids).collect();
    Some(Action {
        command: run,
        success_message: format!("closed {name}"),
        needs_confirmation: true,
        ..Action::default()
    })
}

pub fn launch_app(name: &str, context: &Context) -> Option<Action> {
    let app = context.apps.iter().find(|a| a.name == name)?;
    Some(Action {
        command: vec!["gtk-launch".into(), app.id.clone()],
        success_message: app.name.clone(),
        ..Action::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::COMMANDS;
    use crate::mode::Mode;

    fn run(name: &str, rest: &str) -> String {
        action_for(name, rest).unwrap().command.join(" ")
    }

    #[test]
    fn parses_levels() {
        assert_eq!(run("vol", "40"), "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 40%");
        assert_eq!(run("vol", "-5"), "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 5%-");
        assert_eq!(run("vol", "900%"), "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 100%");
        assert_eq!(run("brightness", "+5"), "caelestia shell brightness set +5%");
        assert_eq!(run("brightness", "-5"), "caelestia shell brightness set 5%-");
        assert_eq!(run("brightness", "0"), "caelestia shell brightness set 1%");
        for bad in ["loud", "+", "4 0", "--5", "$(id)"] {
            assert!(action_for("vol", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_command_has_an_action() {
        for c in COMMANDS.iter().filter(|c| c.mode == Mode::System && !matches!(c.name, "open" | "kill")) {
            assert!(action_for(c.name, c.options.first().unwrap_or(&"")).is_ok(), "{}", c.name);
        }
    }

    #[test]
    fn destructive_commands_need_confirmation() {
        let names: Vec<_> = COMMANDS
            .iter()
            .filter(|c| action_for(c.name, "").is_ok_and(|p| p.needs_confirmation))
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["reboot", "shutdown", "logout"]);
    }

    #[test]
    fn formats_status() {
        assert_eq!(format_status("Volume: 0.62\n"), "62%");
        assert_eq!(format_status("Volume: 0.62 [MUTED]"), "62%, muted");
        assert_eq!(format_status("false"), "off");
    }

    #[test]
    fn expands_custom_commands() {
        let mut custom = CustomCommand {
            name: "lamp".into(),
            run: vec!["~/bin/lamp".into(), "%s".into()],
            options: vec!["on".into(), "off".into()],
            default: "toggle".into(),
            ..CustomCommand::default()
        };
        let command = |c: &CustomCommand, rest: &str| custom_action(c, rest).unwrap().command;
        assert!(command(&custom, "on")[0].ends_with("/bin/lamp") && !command(&custom, "on")[0].starts_with('~'));
        assert_eq!(command(&custom, "on")[1], "on");
        assert_eq!(command(&custom, "")[1], "toggle");
        assert!(custom_action(&custom, "blue; id").is_err());
        custom.options.clear();
        assert_eq!(command(&custom, "blue; id")[1], "blue; id");
    }

    #[test]
    fn protected_processes_are_not_listed() {
        assert!(running_programs().iter().all(|p| p != "Hyprland" && p != "systemd"));
    }

    /// Runs real commands on this machine:
    /// `QUIP_COMMANDS="vol 40; vol" cargo test run_real_commands -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn run_real_commands() {
        config::load().unwrap();
        for line in
            std::env::var("QUIP_COMMANDS").unwrap_or_default().split(';').map(str::trim).filter(|l| !l.is_empty())
        {
            let (name, rest) = crate::commands::split(line);
            let plan = if name == "open" {
                launch_app(rest, &Context { apps: installed_apps(), ..Context::default() })
            } else {
                action_for(name, rest).ok()
            };
            let Some(plan) = plan.filter(|p| !p.needs_confirmation) else {
                println!("/{line}: refused");
                continue;
            };
            let said = glib::MainContext::default().block_on(async {
                if !plan.command.is_empty() {
                    super::run(&plan.command)
                        .await
                        .map_err(|e| if plan.failure_message.is_empty() { e } else { plan.failure_message.clone() })?;
                }
                let answer = if plan.status_command.is_empty() {
                    String::new()
                } else {
                    super::run(&plan.status_command).await?
                };
                Ok::<_, String>(plan.success_message.replace("{}", &format_status(&answer)))
            });
            println!("/{line}: {said:?}");
        }
    }
}
