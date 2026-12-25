//! Input modes, selected by the first character.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Ask,
    System,
    Control,
    Search,
    Calc,
    Shell,
}

impl Mode {
    pub fn from_prefix(c: char) -> Option<Self> {
        Some(match c {
            '/' => Self::System,
            ':' => Self::Control,
            '?' => Self::Search,
            '=' => Self::Calc,
            '$' => Self::Shell,
            _ => return None,
        })
    }

    /// Splits a line such as `/vol 40` into its mode and text.
    pub fn split(line: &str) -> (Self, &str) {
        match line.chars().next().and_then(Self::from_prefix) {
            Some(mode) => (mode, &line[1..]),
            None => (Self::Ask, line),
        }
    }

    /// The inverse of [`Mode::split`].
    pub fn join(self, text: &str) -> String {
        if self == Self::Ask { text.into() } else { format!("{}{text}", self.symbol()) }
    }

    /// Placeholder text of the empty input.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Ask => "Ask anything",
            Self::System => "Do something on the computer",
            Self::Control => "Quip and the conversation",
            Self::Search => "Search the web",
            Self::Calc => "Calculate",
            Self::Shell => "Run in the shell",
        }
    }

    /// The prompt symbol shown before the input.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Ask => "❯",
            Self::System => "/",
            Self::Control => ":",
            Self::Search => "?",
            Self::Calc => "=",
            Self::Shell => "$",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_prefix_becomes_its_own_sign() {
        for c in ['/', ':', '?', '=', '$'] {
            assert_eq!(Mode::from_prefix(c).unwrap().symbol(), c.to_string());
        }
        for c in ['a', '\\', ' ', '❯', '>'] {
            assert!(Mode::from_prefix(c).is_none());
        }
    }
}
