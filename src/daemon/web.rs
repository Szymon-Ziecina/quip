//! Search engines, URLs and the assistant's browser actions.
use crate::config;
use gtk4::gio;
use std::ffi::OsStr;

/// Built-in search engines: accepted names, display name and URL template.
const ENGINES: &[(&[&str], &str, &str)] = &[
    (&["g", "web"], "google", "https://www.google.com/search?q=%s"),
    (&["ddg"], "duckduckgo", "https://duckduckgo.com/?q=%s"),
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

/// Display name of the default search engine.
pub fn default_engine() -> String {
    let c = config::get();
    ENGINES
        .iter()
        .find(|(keys, ..)| keys.contains(&c.search.as_str()))
        .map_or(c.search.clone(), |(_, name, _)| name.to_string())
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

fn search(engine: &str, words: &str) -> Option<Link> {
    let config = config::get();
    let own = config.engines.iter().find(|(n, _)| n == engine).map(|(n, u)| (n.as_str(), u.as_str()));
    let (name, url) = own.or_else(|| ENGINES.iter().find(|(k, ..)| k.contains(&engine)).map(|(_, n, u)| (*n, *u)))?;
    let words = words.trim();
    (!words.is_empty())
        .then(|| Link { url: url.replace("%s", &percent_encode(words)), label: format!("{name} · {words}") })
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
pub fn from_reply(line: &str) -> Option<Link> {
    let line = line.trim();
    if let Some(url) = line.strip_prefix("@open ") {
        return link_to(url);
    }
    let (engine, words) = line.strip_prefix("@search ")?.split_once('|')?;
    let engine = engine.trim().to_lowercase();
    // "web" stands for the default search engine.
    let engine = if engine == "web" { config::get().search.clone() } else { engine };
    search(&engine, words).or_else(|| search("web", words))
}

/// Continues a question on claude.ai.
pub fn claude_chat(question: &str) -> Link {
    let short: String = question.chars().take(1500).collect();
    Link { url: format!("https://claude.ai/new?q={}", percent_encode(&short)), label: "claude.ai".into() }
}

/// Parses the input of the search mode.
pub fn from_query(text: &str) -> Option<Link> {
    let text = text.trim();
    if let Some((first, rest)) = text.split_once(char::is_whitespace) {
        let first = first.to_lowercase();
        if first == "url" {
            let rest = rest.trim();
            return link_to(rest).or_else(|| link_to(&format!("https://{rest}")));
        }
        if let Some(v) = search(&first, rest) {
            return Some(v);
        }
    }
    search(&config::get().search, text).or_else(|| search("web", text))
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

    #[test]
    fn replies() {
        let v = from_reply("@search youtube | klocki hamulcowe & żółć\n").unwrap();
        assert_eq!(
            v.url,
            "https://www.youtube.com/results?search_query=klocki%20hamulcowe%20%26%20%C5%BC%C3%B3%C5%82%C4%87"
        );
        assert_eq!(v.label, "youtube · klocki hamulcowe & żółć");
        assert_eq!(from_reply("@open https://www.youtube.com/").unwrap().label, "youtube.com");
        assert!(from_reply("@search nonsense | cats").unwrap().url.starts_with("https://www.google.com/"));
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
        assert_eq!(from_query("yt miata exhaust").unwrap().label, "youtube · miata exhaust");
        assert_eq!(from_query("miata exhaust").unwrap().label, "google · miata exhaust");
        assert_eq!(from_query("yt").unwrap().label, "google · yt");
        assert_eq!(from_query("url example.com").unwrap().url, "https://example.com");
        assert!(from_query("  ").is_none());
    }
}
