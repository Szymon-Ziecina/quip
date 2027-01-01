//! Storage of API keys, in files that only the owner can read.
//!
//! Each address has its own key, so that changing the address never sends a key to another service. Keys are kept apart from the settings, which are described to the assistant and are often shared or backed up.
use crate::config::Endpoint;
use gtk4::glib;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

fn path(service: &Endpoint) -> PathBuf {
    let host = service.host().to_lowercase();
    let name = host.replace(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-'), "_");
    glib::user_data_dir().join("quip").join(format!("{name}.key"))
}

/// The environment variable that usually holds the key of a service.
fn variable(service: &Endpoint) -> Option<&'static str> {
    match service.host() {
        "api.anthropic.com" => Some("ANTHROPIC_API_KEY"),
        "api.openai.com" => Some("OPENAI_API_KEY"),
        _ => None,
    }
}

/// Accepts a single word of printable ASCII, which is also safe to use in an HTTP header.
fn is_plausible(key: &str) -> bool {
    (8..=500).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

/// Returns the saved key, or else the one in the service's usual environment variable.
pub fn load(service: &Endpoint) -> Option<String> {
    let saved = std::fs::read_to_string(path(service)).ok();
    let key = saved.or_else(|| std::env::var(variable(service)?).ok())?;
    Some(key.trim().to_string()).filter(|k| is_plausible(k))
}

pub fn save(service: &Endpoint, key: &str) -> Result<(), String> {
    let key = key.trim();
    if !is_plausible(key) {
        return Err("The clipboard doesn't hold an API key. Copy the key, then type :key again.".into());
    }
    let write = || -> std::io::Result<()> {
        let path = path(service);
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path.parent().expect("has a folder"))?;
        let new = path.with_extension("new");
        // A leftover file could have other permissions.
        let _ = std::fs::remove_file(&new);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        writeln!(file, "{key}")?;
        std::fs::rename(new, path)
    };
    write().map_err(|e| format!("Can't save the key: {e}"))
}

/// Deletes the saved key. Returns whether there was one.
pub fn delete(service: &Endpoint) -> bool {
    std::fs::remove_file(path(service)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_keys() {
        assert!(is_plausible("sk-ant-api03-abc_DEF"));
        for bad in ["", "short", "two words here", "line\nbreak-in-it", "zażółć-gęślą"] {
            assert!(!is_plausible(bad), "{bad}");
        }
    }
}
