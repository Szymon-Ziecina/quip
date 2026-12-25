//! What each `/` command runs. Programs get their arguments as a list: nothing typed ever goes through a shell.
use crate::commands::{App, World};
use crate::config;
use gtk4::prelude::*;
use gtk4::{gio, glib};
use std::ffi::OsStr;

#[derive(Debug, Default)]
pub struct Plan {
    pub run: Vec<String>,
    /// Said when it worked.
    pub done: String,
    /// Asked afterwards, and put in place of `{}` in `done`.
    pub ask: Vec<String>,
    /// Quip has to be off the screen first.
    pub hide: bool,
    /// Needs a second Enter.
    pub confirm: bool,
    /// Said when it failed without a word.
    pub failed: &'static str,
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

fn home(path: &str) -> String {
    glib::home_dir().join(path).to_string_lossy().into()
}

fn sh(script: &str) -> Vec<String> {
    vec!["sh".into(), "-c".into(), script.into()]
}

/// `40`, `+5` and `-5`, as (sign, number up to 100).
fn level(text: &str) -> Result<(Option<char>, u32), String> {
    let t = text.trim().trim_end_matches('%');
    let sign = t.chars().next().filter(|c| matches!(c, '+' | '-'));
    let number = t.trim_start_matches(['+', '-']);
    let wrong = || format!("\"{text}\" isn't a level. Try 40, +5 or -5.");
    if number.is_empty() || t.len() - number.len() > 1 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(wrong());
    }
    Ok((sign, number.parse::<u32>().map_err(|_| wrong())?.min(100)))
}

/// `on`, `off` or nothing.
fn switch(rest: &str) -> Result<Option<bool>, String> {
    match rest {
        "" => Ok(None),
        "on" => Ok(Some(true)),
        "off" => Ok(Some(false)),
        _ => Err("Only on, off or nothing (to switch over).".into()),
    }
}

pub fn plan(name: &str, rest: &str) -> Result<Plan, String> {
    let p = |run: &str, done: &str| Plan { run: words(run), done: done.into(), ..Plan::default() };
    let hidden = |run: &str| Plan { run: words(run), hide: true, ..Plan::default() };
    let sure = |run: &str| Plan { confirm: true, ..hidden(run) };
    // A helper script of the person's own, that writes 1 or 0 to a file.
    let script = |path: &str, state: &str, what: &str| -> Result<Plan, String> {
        let word = match switch(rest)? { None => "toggle", Some(true) => "on", Some(false) => "off" };
        let ask = sh("[ \"$(cat \"$1\")\" = 1 ] && echo on || echo off").into_iter().chain(["sh".into(), home(state)]).collect();
        Ok(Plan { run: vec![home(path), word.into()], done: format!("{what} {{}}"), ask, ..Plan::default() })
    };
    let caelestia = |target: &str, words3: [&str; 3], get: &str, what: &str| -> Result<Plan, String> {
        let f = match switch(rest)? { None => words3[0], Some(true) => words3[1], Some(false) => words3[2] };
        Ok(Plan { ask: words(&format!("caelestia shell {target} {get}")), ..p(&format!("caelestia shell {target} {f}"), &format!("{what} {{}}")) })
    };
    let ask_volume = "wpctl get-volume @DEFAULT_AUDIO_SINK@";
    let ask_brightness = "caelestia shell brightness get";
    Ok(match name {
        "vol" if rest.is_empty() => Plan { ask: words(ask_volume), done: "volume {}".into(), ..Plan::default() },
        "vol" => {
            let (sign, n) = level(rest)?;
            let to = match sign { None => format!("{n}%"), Some(s) => format!("{n}%{s}") };
            Plan { ask: words(ask_volume), ..p(&format!("wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ {to}"), "volume {}") }
        }
        "mute" => Plan { ask: words(ask_volume), ..p("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle", "volume {}") },
        "brightness" if rest.is_empty() => Plan { ask: words(ask_brightness), done: "brightness {}".into(), ..Plan::default() },
        "brightness" => {
            let to = match level(rest)? {
                (None, n) => format!("{}%", n.max(1)), // 0 is a black screen
                (Some('+'), n) => format!("+{n}%"),
                (_, n) => format!("{n}%-"),
            };
            Plan { ask: words(ask_brightness), ..p(&format!("caelestia shell brightness set {to}"), "brightness {}") }
        }
        "play" => p("caelestia shell mpris playPause", "play / pause"),
        "next" => p("caelestia shell mpris next", "next track"),
        "prev" => p("caelestia shell mpris previous", "previous track"),
        "lock" => hidden("caelestia shell lock lock"),
        "sleep" => hidden("systemctl suspend-then-hibernate"),
        "reboot" => sure("systemctl reboot"),
        "shutdown" => sure("systemctl poweroff"),
        "logout" => sure("uwsm stop"),
        "awake" => script(".config/caelestia/stay-awake/stay-awake", ".cache/stay-awake", "stay awake")?,
        "touch" => script(".config/caelestia/touchscreen/touchscreen", ".local/state/touchscreen", "touchscreen")?,
        "phone" => script(".config/caelestia/phone/phone-notify", ".local/state/phone-notify", "phone alerts")?,
        "ring" | "send" => Plan {
            run: vec![home(".config/caelestia/phone/phone-notify"), if name == "ring" { "ring" } else { "clipboard" }.into()],
            done: if name == "ring" { "ringing the phone" } else { "clipboard sent to the phone" }.into(),
            failed: "No phone connected. It has to be on the same Wi-Fi.",
            ..Plan::default()
        },
        "battery" => match rest.trim_end_matches('%') {
            n @ ("70" | "90" | "100") => Plan {
                failed: "The limit wasn't accepted.",
                ..p(&format!("sudo -n /usr/local/bin/battery-limit {n}"), &format!("battery limit {n}%"))
            },
            _ => return Err("The battery only accepts 70, 90 or 100.".into()),
        },
        "dnd" => caelestia("notifs", ["toggleDnd", "enableDnd", "disableDnd"], "isDndEnabled", "do not disturb")?,
        "game" => caelestia("gameMode", ["toggle", "enable", "disable"], "isEnabled", "game mode")?,
        "wifi" => Plan {
            run: match switch(rest)? {
                None => sh("[ \"$(nmcli radio wifi)\" = enabled ] && w=off || w=on; exec nmcli radio wifi $w"),
                Some(on) => words(if on { "nmcli radio wifi on" } else { "nmcli radio wifi off" }),
            },
            ask: words("nmcli radio wifi"),
            done: "Wi-Fi {}".into(),
            ..Plan::default()
        },
        "bt" => Plan {
            run: match switch(rest)? {
                None => sh("bluetoothctl show | grep -q 'Powered: yes' && w=off || w=on; exec bluetoothctl power $w"),
                Some(on) => words(if on { "bluetoothctl power on" } else { "bluetoothctl power off" }),
            },
            ask: sh("bluetoothctl show | grep -q 'Powered: yes' && echo on || echo off"),
            done: "Bluetooth {}".into(),
            ..Plan::default()
        },
        "shot" => hidden("caelestia screenshot"),
        "shotarea" => hidden("caelestia shell picker openFreeze"),
        "rec" => hidden("caelestia record"),
        "recarea" => hidden("caelestia record -r"),
        "pick" => hidden("hyprpicker -a"),
        "dark" => p("caelestia scheme set -m dark", "dark colours"),
        "light" => p("caelestia scheme set -m light", "light colours"),
        "wall" => p("caelestia wallpaper -r", "new wallpaper"),
        "claude" => Plan {
            run: ["hyprctl", "eval", "hl.dispatch(hl.dsp.workspace.toggle_special(\"claude\"))"].map(String::from).into(),
            hide: true,
            ..Plan::default()
        },
        "term" => p("gtk-launch foot", "terminal"),
        _ => match config::get().commands.iter().find(|(n, _)| n == name) {
            // It may be a program that stays open, so don't wait for it on screen.
            Some((_, words)) => Plan { run: words.iter().map(|w| w.replace("%s", rest)).collect(), hide: true, ..Plan::default() },
            None => return Err(format!("There is no /{name}.")),
        },
    })
}

/// "Volume: 0.62 [MUTED]" -> "62%, muted", "0.45" -> "45%", "true" -> "on".
pub fn tidy(answer: &str) -> String {
    let a = answer.trim();
    match a {
        "true" | "enabled" => return "on".into(),
        "false" | "disabled" => return "off".into(),
        _ => {}
    }
    match a.split_whitespace().find_map(|w| w.parse::<f64>().ok()) {
        Some(n) => format!("{:.0}%{}", n * 100.0, if a.contains("MUTED") { ", muted" } else { "" }),
        None => a.into(),
    }
}

/// Start something and don't wait for it.
pub fn start(args: &[String]) -> bool {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    gio::Subprocess::newv(&args, gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE).is_ok()
}

/// Run to the end. Ok is what it printed, Err its last words.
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

/// Closing one of these would take the whole session down.
const VITAL: &[&str] = &[
    "systemd", "(sd-pam)", "Hyprland", "start-hyprland", "uwsm", "quip-daemon", "qs", "quickshell", "dbus-broker",
    "dbus-broker-lau", "dbus-daemon", "pipewire", "pipewire-pulse", "wireplumber", "Xwayland", "sudo", "login",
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
            (!VITAL.contains(&name.as_str())).then_some((pid, name))
        })
        .collect()
}

pub fn programs() -> Vec<String> {
    let mut names: Vec<String> = processes().into_iter().map(|(_, n)| n).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

pub fn kill(name: &str) -> Option<Plan> {
    let pids: Vec<String> = processes().into_iter().filter(|(_, n)| n == name).map(|(p, _)| p.to_string()).collect();
    if pids.is_empty() {
        return None;
    }
    let run = ["kill", "-TERM", "--"].map(String::from).into_iter().chain(pids).collect();
    Some(Plan { run, done: format!("closed {name}"), confirm: true, ..Plan::default() })
}

pub fn open(name: &str, world: &World) -> Option<Plan> {
    let app = world.apps.iter().find(|a| a.name == name)?;
    Some(Plan { run: vec!["gtk-launch".into(), app.id.clone()], done: app.name.clone(), ..Plan::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::COMMANDS;
    use crate::prefix::Mode;

    fn run(name: &str, rest: &str) -> String {
        plan(name, rest).unwrap().run.join(" ")
    }

    #[test]
    fn levels() {
        assert_eq!(run("vol", "40"), "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 40%");
        assert_eq!(run("vol", "-5"), "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 5%-");
        assert_eq!(run("vol", "900%"), "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 100%");
        assert_eq!(run("brightness", "+5"), "caelestia shell brightness set +5%");
        assert_eq!(run("brightness", "-5"), "caelestia shell brightness set 5%-");
        assert_eq!(run("brightness", "0"), "caelestia shell brightness set 1%");
        for bad in ["loud", "+", "4 0", "--5", "$(id)"] {
            assert!(plan("vol", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_command_in_the_list_has_a_plan() {
        for c in COMMANDS.iter().filter(|c| c.mode == Mode::Laptop && !matches!(c.name, "open" | "kill")) {
            assert!(plan(c.name, c.options.first().unwrap_or(&"")).is_ok(), "{}", c.name);
        }
    }

    #[test]
    fn only_these_need_a_second_enter() {
        let names: Vec<_> = COMMANDS.iter().filter(|c| plan(c.name, "").is_ok_and(|p| p.confirm)).map(|c| c.name).collect();
        assert_eq!(names, ["reboot", "shutdown", "logout"]);
    }

    #[test]
    fn answers_read_well() {
        assert_eq!(tidy("Volume: 0.62\n"), "62%");
        assert_eq!(tidy("Volume: 0.62 [MUTED]"), "62%, muted");
        assert_eq!(tidy("false"), "off");
    }

    #[test]
    fn vital_programs_are_not_offered() {
        assert!(programs().iter().all(|p| p != "Hyprland" && p != "systemd"));
    }

    /// Really runs commands: QUIP_TRY="vol 40; vol" cargo test really_run -- --ignored --nocapture
    #[test]
    #[ignore]
    fn really_run() {
        for line in std::env::var("QUIP_TRY").unwrap_or_default().split(';').map(str::trim).filter(|l| !l.is_empty()) {
            let (name, rest) = crate::commands::split(line);
            let plan = if name == "open" { open(rest, &World { apps: installed_apps(), ..World::default() }) } else { plan(name, rest).ok() };
            let Some(plan) = plan.filter(|p| !p.confirm) else { println!("/{line}: refused"); continue };
            let said = glib::MainContext::default().block_on(async {
                if !plan.run.is_empty() {
                    super::run(&plan.run).await.map_err(|e| if plan.failed.is_empty() { e } else { plan.failed.into() })?;
                }
                let answer = if plan.ask.is_empty() { String::new() } else { super::run(&plan.ask).await? };
                Ok::<_, String>(plan.done.replace("{}", &tidy(&answer)))
            });
            println!("/{line}: {said:?}");
        }
    }
}
