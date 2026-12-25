//! Colours from Caelestia, which follow the wallpaper.
use gtk4::gdk::RGBA;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub card: RGBA,
    /// Inner boxes, and things under the mouse.
    pub inner: RGBA,
    pub selected: RGBA,
    pub text: RGBA,
    pub quiet: RGBA,
    pub accent: RGBA,
    pub on_accent: RGBA,
    pub error: RGBA,
}

fn hex(s: &str) -> Option<RGBA> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let part = |i| u8::from_str_radix(&s[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
    Some(RGBA::new(part(0)?, part(2)?, part(4)?, 1.0))
}

fn mix(a: RGBA, b: RGBA, t: f32) -> RGBA {
    let m = |x: f32, y: f32| x + (y - x) * t;
    RGBA::new(m(a.red(), b.red()), m(a.green(), b.green()), m(a.blue(), b.blue()), m(a.alpha(), b.alpha()))
}

impl Default for Theme {
    fn default() -> Self {
        let c = |s| hex(s).unwrap();
        Self {
            card: c("171a1f"),
            inner: c("1d2026"),
            selected: c("23262d"),
            text: c("e3e5f0"),
            quiet: c("a8abb5"),
            accent: c("b6c7ed"),
            on_accent: c("304060"),
            error: c("fa746f"),
        }
    }
}

impl Theme {
    pub fn path() -> PathBuf {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| gtk4::glib::home_dir().join(".local/state")).join("caelestia/scheme.json")
    }

    /// None while the file is missing or half written.
    pub fn load() -> Option<Self> {
        Self::parse(&std::fs::read_to_string(Self::path()).ok()?)
    }

    fn parse(json: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let c = v.get("colours")?;
        let get = |k: &str| hex(c.get(k)?.as_str()?);
        Some(Self {
            card: get("surfaceContainer")?,
            inner: get("surfaceContainerHigh")?,
            selected: get("surfaceContainerHighest")?,
            text: get("onSurface")?,
            quiet: get("onSurfaceVariant")?,
            accent: get("primary")?,
            on_accent: get("onPrimary")?,
            error: get("error")?,
        })
    }

    pub fn mix(a: &Self, b: &Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0) as f32;
        Self {
            card: mix(a.card, b.card, t),
            inner: mix(a.inner, b.inner, t),
            selected: mix(a.selected, b.selected, t),
            text: mix(a.text, b.text, t),
            quiet: mix(a.quiet, b.quiet, t),
            accent: mix(a.accent, b.accent, t),
            on_accent: mix(a.on_accent, b.on_accent, t),
            error: mix(a.error, b.error, t),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_scheme() {
        let json = r#"{"colours":{"surfaceContainer":"000000","onSurface":"ffffff","onSurfaceVariant":"808080","primary":"ff0000","onPrimary":"00ff00","surfaceContainerHigh":"111111","surfaceContainerHighest":"222222","error":"ff0000"}}"#;
        let t = Theme::parse(json).unwrap();
        assert_eq!(t.accent, RGBA::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(t.card, RGBA::new(0.0, 0.0, 0.0, 1.0));
    }

    #[test]
    fn refuses_broken_files() {
        assert!(Theme::parse("{\"colours\": {").is_none());
        assert!(Theme::parse("{\"colours\": {\"primary\": \"zzzzzz\"}}").is_none());
    }
}
