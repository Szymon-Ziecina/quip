//! Search engines, URLs and the assistant's browser actions.
use crate::config;
use gtk4::gio;
use std::ffi::OsStr;

/// Built-in search engines: accepted names, display name and URL template.
const ENGINES: &[(&[&str], &str, &str)] = &[
    (&["g", "web"], "google", "https://www.google.com/search?q=%s"),
    (&["ddg"], "duckduckgo", "https://duckduckgo.com/?q=%s"),
    (&["bing"], "bing", "https://www.bing.com/search?q=%s"),
    (&["brave"], "brave", "https://search.brave.com/search?q=%s"),
    (&["startpage"], "startpage", "https://www.startpage.com/sp/search?query=%s"),
    (&["ecosia"], "ecosia", "https://www.ecosia.org/search?q=%s"),
    (&["qwant"], "qwant", "https://www.qwant.com/?q=%s"),
    (&["img", "images"], "images", "https://www.google.com/search?udm=2&q=%s"),
    (&["yt", "youtube"], "youtube", "https://www.youtube.com/results?search_query=%s"),
    (&["maps"], "maps", "https://www.google.com/maps/search/?api=1&query=%s"),
    (&["wiki"], "wikipedia", "https://en.wikipedia.org/w/index.php?search=%s"),
    (&["wikipl"], "wikipedia", "https://pl.wikipedia.org/w/index.php?search=%s"),
    (&["gh", "github"], "github", "https://github.com/search?q=%s"),
    (&["aur"], "aur", "https://aur.archlinux.org/packages?K=%s"),
    (&["arch"], "archwiki", "https://wiki.archlinux.org/index.php?search=%s"),
    (&["hypr"], "hyprland wiki", "https://www.google.com/search?q=site%3Awiki.hypr.land+%s"),
    (&["tr", "translate"], "translate", "https://translate.google.com/?sl=auto&op=translate&text=%s"),
    (&["allegro"], "allegro", "https://allegro.pl/listing?string=%s"),
    (&["reddit"], "reddit", "https://www.reddit.com/search/?q=%s"),
    (&["shopping"], "shopping", "https://www.google.com/search?udm=28&q=%s"),
];

/// General search engines offered when no default is set: short name, display name and a note.
pub const DEFAULT_CHOICES: &[(&str, &str, &str)] = &[
    ("g", "Google", "google.com"),
    ("ddg", "DuckDuckGo", "duckduckgo.com"),
    ("bing", "Bing", "bing.com"),
    ("brave", "Brave Search", "search.brave.com"),
    ("startpage", "Startpage", "startpage.com"),
    ("ecosia", "Ecosia", "ecosia.org"),
    ("qwant", "Qwant", "qwant.com"),
];

/// Short and display names of all available search engines.
pub fn engines() -> Vec<(String, String)> {
    let built_in = ENGINES.iter().filter(|(k, ..)| k[0] != "shopping").map(|(keys, name, _)| {
        (keys[0].to_string(), if keys[0] == "wikipl" { "wikipedia, Polish".into() } else { name.to_string() })
    });
    config::get().engines.iter().map(|(n, _)| (n.clone(), n.clone())).chain(built_in).collect()
}

pub fn is_engine(name: &str) -> bool {
    ENGINES.iter().any(|(keys, ..)| keys.contains(&name))
}

/// Display name of the default search engine. Empty if none is set.
pub fn default_engine() -> String {
    let c = config::get();
    ENGINES
        .iter()
        .find(|(keys, ..)| keys.contains(&c.search.as_str()))
        .map_or(c.search.clone(), |(_, name, _)| name.to_string())
}

/// What a search or an action leads to.
#[derive(Debug, PartialEq)]
pub enum Target {
    Open(Link),
    /// These words need the default search engine, and none is set.
    ChooseEngine(String),
}

#[derive(Debug, PartialEq)]
pub struct Link {
    pub url: String,
    /// Shown to the user, for example `youtube · brake pads`.
    pub label: String,
}

fn percent_encode(words: &str) -> String {
    let mut out = String::new();
    for b in words.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn search(engine: &str, words: &str) -> Option<Link> {
    let config = config::get();
    let own = config.engines.iter().find(|(n, _)| n == engine).map(|(n, u)| (n.as_str(), u.as_str()));
    let (name, url) = own.or_else(|| ENGINES.iter().find(|(k, ..)| k.contains(&engine)).map(|(_, n, u)| (*n, *u)))?;
    let words = words.trim();
    (!words.is_empty())
        .then(|| Link { url: url.replace("%s", &percent_encode(words)), label: format!("{name} · {words}") })
}

fn search_by_default(words: &str) -> Option<Target> {
    let words = words.trim();
    if words.is_empty() {
        return None;
    }
    Some(search(&config::get().search, words).map_or_else(|| Target::ChooseEngine(words.into()), Target::Open))
}

/// Checks the address of a search engine typed by the user. Returns a short name for it and the complete address.
pub fn custom_engine(address: &str) -> Result<(String, String), &'static str> {
    let address = address.trim();
    let url = if address.contains("://") { address.to_string() } else { format!("https://{address}") };
    if !url.contains("%s") {
        return Err("needs %s for the words");
    }
    if !is_web_address(&url.replace("%s", "x")) {
        return Err("not a web address");
    }
    let host = url.split_once("://").map_or("", |(_, rest)| rest).split(['/', '?', '#', ':']).next().unwrap_or("");
    let host = host.to_lowercase();
    let host = host.trim_start_matches("www.").trim_start_matches("search.");
    let label = host.split('.').next().unwrap_or("");
    let named = (1..=18).contains(&label.len())
        && label.starts_with(|c: char| c.is_ascii_lowercase())
        && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let base = if named { label } else { "custom" };
    // Don't replace a different search engine that has the same name.
    let config = config::get();
    let is_taken = |name: &str| config.engines.iter().any(|(n, u)| n == name && *u != url);
    let name = std::iter::once(base.to_string())
        .chain((2..100).map(|i| format!("{base}{i}")))
        .find(|name| !is_taken(name))
        .ok_or("too many with this name")?;
    Ok((name, url))
}

/// Accepts only http(s) URLs without credentials, whitespace or characters that are unsafe to pass on.
pub fn is_web_address(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && host.starts_with(|c: char| c.is_alphanumeric() || c == '[')
        && !host.contains('@')
        && !url.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '"' | '<' | '>'))
}

fn link_to(url: &str) -> Option<Link> {
    let url = url.trim();
    is_web_address(url).then(|| {
        let label = url.split_once("://").map_or(url, |(_, r)| r).trim_start_matches("www.").trim_end_matches('/');
        Link { url: url.into(), label: label.into() }
    })
}

/// Parses an action such as `@open https://...` or `@search youtube | words`. Returns `None` for ordinary text.
pub fn from_reply(line: &str) -> Option<Target> {
    let line = line.trim();
    if let Some(url) = line.strip_prefix("@open ") {
        return link_to(url).map(Target::Open);
    }
    let (engine, words) = line.strip_prefix("@search ")?.split_once('|')?;
    let engine = engine.trim().to_lowercase();
    // "web" stands for the default search engine, which also replaces unknown ones.
    let named = if engine == "web" { None } else { search(&engine, words) };
    named.map(Target::Open).or_else(|| search_by_default(words))
}

/// Continues a question on claude.ai.
pub fn claude_chat(question: &str) -> Link {
    let short: String = question.chars().take(1500).collect();
    Link { url: format!("https://claude.ai/new?q={}", percent_encode(&short)), label: "claude.ai".into() }
}

/// Parses the input of the search mode.
pub fn from_query(text: &str) -> Option<Target> {
    let text = text.trim();
    if let Some((first, rest)) = text.split_once(char::is_whitespace) {
        let first = first.to_lowercase();
        if first == "url" {
            let rest = rest.trim();
            return link_to(rest).or_else(|| link_to(&format!("https://{rest}"))).map(Target::Open);
        }
        if let Some(v) = search(&first, rest) {
            return Some(Target::Open(v));
        }
    }
    search_by_default(text)
}

/// Opens a URL in the default browser. Returns `false` if that isn't possible.
pub fn open(url: &str) -> bool {
    is_web_address(url)
        && gio::Subprocess::newv(
            &[OsStr::new("xdg-open"), OsStr::new(url)],
            gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
        )
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(target: Option<Target>) -> Link {
        match target {
            Some(Target::Open(link)) => link,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn replies() {
        let v = link(from_reply("@search youtube | klocki hamulcowe & żółć\n"));
        assert_eq!(
            v.url,
            "https://www.youtube.com/results?search_query=klocki%20hamulcowe%20%26%20%C5%BC%C3%B3%C5%82%C4%87"
        );
        assert_eq!(v.label, "youtube · klocki hamulcowe & żółć");
        assert_eq!(link(from_reply("@open https://www.youtube.com/")).label, "youtube.com");
        // Without a default search engine, the user has to choose one.
        for text in ["@search nonsense | cats", "@search web | cats"] {
            assert_eq!(from_reply(text), Some(Target::ChooseEngine("cats".into())));
        }
        for text in
            ["@open file:///etc/passwd", "@open javascript:alert(1)", "@search youtube |", "@home is nice", "hello"]
        {
            assert!(from_reply(text).is_none(), "{text}");
        }
    }

    #[test]
    fn addresses() {
        for ok in ["https://a.pl", "http://localhost:8080/x?y=1#z", "HTTPS://A.PL"] {
            assert!(is_web_address(ok), "{ok}");
        }
        for bad in [
            "ftp://a.pl",
            "https://",
            "https:///x",
            "https://google.com@evil.com",
            "https://a.pl/ b",
            "a.pl",
            "https://-x",
        ] {
            assert!(!is_web_address(bad), "{bad}");
        }
    }

    #[test]
    fn typed() {
        assert_eq!(link(from_query("yt miata exhaust")).label, "youtube · miata exhaust");
        assert_eq!(from_query(" miata exhaust"), Some(Target::ChooseEngine("miata exhaust".into())));
        assert_eq!(from_query("yt"), Some(Target::ChooseEngine("yt".into())));
        assert_eq!(link(from_query("url example.com")).url, "https://example.com");
        assert!(from_query("  ").is_none());
    }

    #[test]
    fn choices() {
        for (key, ..) in DEFAULT_CHOICES {
            assert!(search(key, "a b").unwrap().url.ends_with("=a%20b"), "{key}");
        }
        let custom = |address| custom_engine(address).map(|(name, _)| name);
        assert_eq!(custom_engine(" kagi.com/search?q=%s"), Ok(("kagi".into(), "https://kagi.com/search?q=%s".into())));
        assert_eq!(custom("https://search.example.org/?q=%s").unwrap(), "example");
        assert_eq!(custom("http://192.168.1.2:8080/?q=%s").unwrap(), "custom");
        for bad in ["kagi.com", "", "file:///%s", "https://a.pl/%s\"\n[commands]", "https://a.pl/? %s"] {
            assert!(custom(bad).is_err(), "{bad}");
        }
    }
}
