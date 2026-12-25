//! Persistent question history, newest last. The file is readable only by its owner.
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

const MAX_ENTRIES: usize = 200;

fn path() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map_or_else(|| gtk4::glib::home_dir().join(".local/state"), PathBuf::from)
        .join("quip/history")
}

pub fn load() -> Vec<String> {
    let text = std::fs::read_to_string(path()).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

pub fn add(all: &mut Vec<String>, line: String) {
    all.retain(|l| *l != line);
    all.push(line);
    if all.len() > MAX_ENTRIES {
        all.drain(..all.len() - MAX_ENTRIES);
    }
}

pub fn save(all: &[String]) -> std::io::Result<()> {
    let path = path();
    std::fs::create_dir_all(path.parent().expect("has a folder"))?;
    let new = path.with_extension("new");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    for line in all {
        writeln!(f, "{}", serde_json::Value::from(line.as_str()))?;
    }
    std::fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_without_repeats() {
        let mut all = vec![];
        for i in 0..250 {
            add(&mut all, i.to_string());
        }
        add(&mut all, "100".into());
        assert_eq!((all.len(), all[0].as_str(), all[199].as_str()), (200, "50", "100"));
    }
}
