//! Registers the key combination that opens the bar with Hyprland.
//!
//! The binding is added at run time and is lost when Hyprland reloads its configuration, so it has to be applied again
//! after that. Only bindings marked with [`DESCRIPTION`] are ever removed.
use crate::ipc;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// Identifies Quip's own binding.
const DESCRIPTION: &str = "Quip";
/// The modifiers with Hyprland's bit for each.
const MODIFIERS: [(&str, u64); 4] = [("SUPER", 64), ("CTRL", 4), ("ALT", 8), ("SHIFT", 1)];

/// Hyprland's runtime folder, or `None` on other desktops.
pub fn hyprland_dir() -> Option<PathBuf> {
    Some(ipc::runtime_dir().join("hypr").join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?))
}

#[derive(Clone, Debug)]
struct Hotkey {
    modifiers: u64,
    key: String,
}

impl PartialEq for Hotkey {
    fn eq(&self, other: &Self) -> bool {
        self.modifiers == other.modifiers && self.key.eq_ignore_ascii_case(&other.key)
    }
}

impl Hotkey {
    /// Parses a combination such as `Super+Space`. Rejects single keys that are needed for typing.
    fn parse(text: &str) -> Option<Self> {
        let mut parts: Vec<String> = text.split('+').map(|p| p.trim().to_uppercase()).collect();
        let key = parts.pop()?;
        let original = text.rsplit('+').next()?.trim();
        let mut modifiers = 0;
        for part in parts {
            let name = match part.as_str() {
                "WIN" | "META" | "LOGO" | "MOD4" => "SUPER",
                "CONTROL" => "CTRL",
                other => other,
            };
            modifiers |= MODIFIERS.iter().find(|(n, _)| *n == name)?.1;
        }
        let code = key.strip_prefix("CODE:").map(|n| n.parse::<u8>().is_ok());
        let word = (1..=40).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let function_key = key.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok());
        let special = code.is_some() || function_key || key.starts_with("XF86");
        let is_modifier = MODIFIERS.iter().any(|(n, _)| *n == key);
        if !code.unwrap_or(word) || is_modifier || (modifiers & !1 == 0 && !special) {
            return None;
        }
        // Names of media keys are case-sensitive.
        let key = if key.starts_with("XF86") {
            original.into()
        } else if code.is_some() {
            key.to_lowercase()
        } else {
            key
        };
        Some(Self { modifiers, key })
    }

    fn names(&self) -> impl Iterator<Item = &'static str> {
        MODIFIERS.iter().filter(|(_, bit)| self.modifiers & bit != 0).map(|(n, _)| *n)
    }

    fn to_lua(&self) -> String {
        self.names().map(String::from).chain([self.key.clone()]).collect::<Vec<_>>().join(" + ")
    }

    /// The combination in the syntax of `hyprland.conf`.
    fn to_conf(&self) -> String {
        format!("{},{}", self.names().collect::<Vec<_>>().join(" "), self.key)
    }

    fn from_binding(b: &Value) -> Option<Self> {
        let code = b["keycode"].as_u64().unwrap_or(0);
        let key = if code > 0 { format!("code:{code}") } else { b["key"].as_str()?.into() };
        Some(Self { modifiers: b["modmask"].as_u64()?, key })
    }
}

/// Returns the combination in its usual spelling, or `None` if it isn't usable. `none` stands for no binding.
pub fn normalise(text: &str) -> Option<String> {
    if text.trim().eq_ignore_ascii_case("none") {
        return Some("none".into());
    }
    Some(Hotkey::parse(text)?.to_lua())
}

fn request(command: &str) -> Result<String, String> {
    let dir = hyprland_dir().ok_or("Hyprland isn't running")?;
    let talk = || -> std::io::Result<String> {
        let mut socket = UnixStream::connect(dir.join(".socket.sock"))?;
        socket.set_read_timeout(Some(Duration::from_secs(1)))?;
        socket.write_all(command.as_bytes())?;
        let mut reply = String::new();
        socket.read_to_string(&mut reply)?;
        Ok(reply.trim().to_string())
    };
    talk().map_err(|e| format!("Hyprland doesn't answer: {e}"))
}

fn bindings() -> Result<Vec<Value>, String> {
    serde_json::from_str(&request("j/binds")?).map_err(|_| "Hyprland's key list isn't readable".into())
}

fn is_ours(b: &Value) -> bool {
    b["description"] == DESCRIPTION
}

/// Finds out whether the combination already does something else.
fn check_free(wanted: &Hotkey, bindings: &[Value]) -> Result<(), String> {
    let taken = |b: &&Value| {
        !is_ours(b) && b["submap"].as_str().unwrap_or("").is_empty() && Hotkey::from_binding(b).as_ref() == Some(wanted)
    };
    match bindings.iter().find(taken) {
        Some(_) => Err(format!("{} already does something else. Choose another combination.", wanted.to_lua())),
        None => Ok(()),
    }
}

/// Checks that the combination could be used, without changing anything.
pub fn check(text: &str) -> Result<(), String> {
    match Hotkey::parse(text) {
        Some(wanted) if hyprland_dir().is_some() => check_free(&wanted, &bindings()?),
        _ => Ok(()), // `none`, invalid (reported by the settings) or another desktop
    }
}

/// Runs a command in the syntax of Hyprland's Lua configuration, or else of `hyprland.conf`.
fn run(lua: &str, conf: &str) -> Result<(), String> {
    let reply = request(&format!("/eval {lua}"))?;
    if reply == "ok" {
        return Ok(());
    }
    match request(&format!("/keyword {conf}"))? {
        ok if ok == "ok" => Ok(()),
        _ => Err(format!("Hyprland rejected the key: {reply}")),
    }
}

/// Binds the combination and removes a previous one. Does nothing on other desktops.
pub fn apply(text: &str) -> Result<(), String> {
    if hyprland_dir().is_none() {
        return Ok(());
    }
    let bindings = bindings()?;
    let wanted = Hotkey::parse(text);
    let mut bound = false;
    if let Some(wanted) = &wanted {
        check_free(wanted, &bindings)?;
    }
    for old in bindings.iter().filter(|b| is_ours(b)).filter_map(Hotkey::from_binding) {
        if Some(&old) == wanted.as_ref() {
            bound = true;
        } else {
            run(&format!("hl.unbind(\"{}\")", old.to_lua()), &format!("unbind {}", old.to_conf()))?;
        }
    }
    let Some(wanted) = wanted.filter(|_| !bound) else { return Ok(()) };
    let program = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("quip");
    let command = format!("'{}' toggle", program.to_string_lossy().replace('\'', r"'\''"));
    run(
        &format!(
            "hl.bind(\"{}\", hl.dsp.exec_cmd({}), {{ description = \"{DESCRIPTION}\" }})",
            wanted.to_lua(),
            Value::from(command.as_str()) // JSON strings without control characters are valid in Lua
        ),
        &format!("bindd {},{DESCRIPTION},exec,{command}", wanted.to_conf()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_combinations() {
        for (text, normal) in [
            ("SUPER + SPACE", "SUPER + SPACE"),
            ("shift+super+a", "SUPER + SHIFT + A"),
            ("Win + slash", "SUPER + SLASH"),
            ("ctrl+control+q", "CTRL + Q"),
            ("F12", "F12"),
            ("XF86Assistant", "XF86Assistant"),
            ("code:201", "code:201"),
            ("None", "none"),
        ] {
            assert_eq!(normalise(text).as_deref(), Some(normal), "{text}");
        }
        for bad in ["", "A", "SHIFT + A", "SPACE", "SUPER", "SUPER + SHIFT", "HYPER + A", "SUPER + ", "code:x"] {
            assert_eq!(normalise(bad), None, "{bad}");
        }
        // The text ends up in Lua code.
        assert_eq!(normalise("SUPER + A\", os.exit()) --"), None);
    }

    #[test]
    fn notices_taken_combinations() {
        let binding = |key: &str, description: &str, submap: &str| json!({"modmask": 64, "key": key, "keycode": 0, "description": description, "submap": submap});
        let wanted = Hotkey::parse("SUPER + SPACE").unwrap();
        assert!(check_free(&wanted, &[binding("Space", "", "")]).is_err());
        for free in [binding("Space", DESCRIPTION, ""), binding("Space", "", "resize"), binding("A", "", "")] {
            assert!(check_free(&wanted, &[free]).is_ok());
        }
    }
}
