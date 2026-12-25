//! A minimal Markdown parser: bold, italics, code, lists and links.
//!
//! Results are ranges of the source text, so that chunks can fade in independently of their styling.
use crate::web::is_web_address;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(Range<usize>),
    /// The marker ("•" or "2."), nesting depth, and the text after it.
    Item(String, usize, Range<usize>),
    Code(Range<usize>),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Run {
    pub range: Range<usize>,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<String>,
}

fn list_marker(line: &str) -> Option<(String, usize, usize)> {
    let body = line.trim_start();
    let indent = line.len() - body.len();
    let len = body.find(' ')?;
    let mark = &body[..len];
    let number = mark
        .strip_suffix(['.', ')'])
        .is_some_and(|n| !n.is_empty() && n.len() < 4 && n.bytes().all(|b| b.is_ascii_digit()));
    if !number && !matches!(mark, "-" | "*" | "+" | "•") {
        return None;
    }
    let text = body[len..].len() - body[len..].trim_start().len();
    Some((if number { mark.to_string() } else { "•".into() }, (indent / 2).min(3), indent + len + text))
}

pub fn blocks(src: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut at = 0;
    let mut code = false;
    let mut joined = false; // whether this line continues the previous block
    for full in src.split_inclusive('\n') {
        let line = full.trim_end_matches(['\n', '\r']);
        let (start, end) = (at, at + line.len());
        at += full.len();
        if line.trim_start().starts_with("```") {
            code = !code;
            if code {
                out.push(Block::Code(at..at));
            }
            joined = false;
        } else if code {
            if let Some(Block::Code(r)) = out.last_mut() {
                r.end = end;
            }
        } else if line.trim().is_empty() {
            joined = false;
        } else if let Some((mark, depth, skip)) = list_marker(line) {
            out.push(Block::Item(mark, depth, start + skip..end));
            joined = true;
        } else if let (true, Some(Block::Text(r) | Block::Item(_, _, r))) = (joined, out.last_mut()) {
            r.end = end;
        } else {
            out.push(Block::Text(start..end));
            joined = true;
        }
    }
    out
}

/// Parses the styled runs of `src[range]`. While streaming, unclosed styles are applied already, to avoid flicker.
pub fn inline(src: &str, range: Range<usize>, streaming: bool) -> Vec<Run> {
    let end = range.end;
    let mut runs = Vec::new();
    let (mut bold, mut italic) = (false, false);
    let mut i = range.start;
    let mut from = i;
    // Headings are rendered as bold text.
    let hashes = src[i..end].bytes().take_while(|b| *b == b'#').count();
    let heading = (1..=6).contains(&hashes) && src[i + hashes..end].starts_with(' ');
    if heading {
        i += hashes + 1;
        from = i;
    }
    let flush = |runs: &mut Vec<Run>, r: Range<usize>, bold: bool, italic: bool| {
        if !r.is_empty() {
            runs.push(Run { range: r, bold: bold || heading, italic, ..Run::default() });
        }
    };
    while i < end {
        let rest = &src[i..end];
        let before = src[range.start..i].chars().next_back();
        let c = rest.chars().next().unwrap();
        // The length of the markup to skip, and the style it toggles.
        if c == '\\' && rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) {
            flush(&mut runs, from..i, bold, italic);
            from = i + 1;
            i += 2;
            continue;
        }
        if c == '`' {
            let close = rest[1..].find('`').map(|n| i + 1 + n);
            if close.is_some() || streaming {
                let stop = close.unwrap_or(end);
                flush(&mut runs, from..i, bold, italic);
                if stop > i + 1 {
                    runs.push(Run { range: i + 1..stop, code: true, bold, italic, link: None });
                }
                i = (stop + 1).min(end);
                from = i;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("**") {
            let opens = !after.starts_with(char::is_whitespace) && (after.contains("**") || streaming);
            if bold || opens {
                flush(&mut runs, from..i, bold, italic);
                bold = !bold;
                i += 2;
                from = i;
                continue;
            }
            i += 2;
            continue;
        }
        if c == '*' || c == '_' {
            let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            let after = rest[1..].chars().next();
            let closes = italic && before.is_some_and(|c| !c.is_whitespace()) && (c == '*' || !word(after));
            let opens = !italic
                && after.is_some_and(|c| !c.is_whitespace())
                && !word(before)
                && (rest[1..].contains(c) || (streaming && c == '*'));
            if closes || opens {
                flush(&mut runs, from..i, bold, italic);
                italic = !italic;
                i += 1;
                from = i;
                continue;
            }
        }
        if c == '['
            && let Some(mid) = rest.find("](")
            && let Some(close) = rest[mid..].find(')')
            && is_web_address(&rest[mid + 2..mid + close])
        {
            flush(&mut runs, from..i, bold, italic);
            let link = Some(rest[mid + 2..mid + close].to_string());
            runs.push(Run { range: i + 1..i + mid, bold, italic, code: false, link });
            i += mid + close + 1;
            from = i;
            continue;
        }
        if c == 'h' && !before.is_some_and(char::is_alphanumeric) {
            let len = rest
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | '>' | ']' | '"' | '*' | '`'))
                .unwrap_or(rest.len());
            let url = rest[..len].trim_end_matches(['.', ',', ';', ':', '!', '?']);
            if is_web_address(url) {
                flush(&mut runs, from..i, bold, italic);
                runs.push(Run { range: i..i + url.len(), bold, italic, code: false, link: Some(url.into()) });
                i += url.len();
                from = i;
                continue;
            }
        }
        i += c.len_utf8();
    }
    flush(&mut runs, from..end, bold, italic);
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders styles as text for assertions: b[..] i[..] c[..] l[..]
    fn show(src: &str, streaming: bool) -> String {
        inline(src, 0..src.len(), streaming)
            .iter()
            .map(|r| {
                let t = &src[r.range.clone()];
                let mut s = String::new();
                for (on, k) in [(r.bold, 'b'), (r.italic, 'i'), (r.code, 'c'), (r.link.is_some(), 'l')] {
                    if on {
                        s.push(k);
                    }
                }
                if s.is_empty() { t.to_string() } else { format!("{s}[{t}]") }
            })
            .collect()
    }

    #[test]
    fn styles() {
        assert_eq!(show("a **b** *c* `d*e*` _f_", false), "a b[b] i[c] c[d*e*] i[f]");
        assert_eq!(show("2 * 3 * 4 and snake_case_name", false), "2 * 3 * 4 and snake_case_name");
        assert_eq!(show("**żółć** i **more", false), "b[żółć] i **more");
        assert_eq!(show(r"\*not\*", false), "*not*");
        assert_eq!(show("## Title", false), "b[Title]");
    }

    #[test]
    fn unfinished_styles_while_streaming() {
        assert_eq!(show("so **bol", true), "so b[bol]");
        assert_eq!(show("run `ls -", true), "run c[ls -]");
    }

    #[test]
    fn links() {
        assert_eq!(show("see [docs](https://a.pl/x) or https://b.pl/y.", false), "see l[docs] or l[https://b.pl/y].");
        assert_eq!(show("[x](javascript:alert)", false), "[x](javascript:alert)");
    }

    #[test]
    fn splits_blocks() {
        let src = "Intro\nmore\n\n- one\n- two\n  still two\n1. first\n\n```sh\nls -la\n\ncd /\n```\nend";
        let text = |r: &Range<usize>| src[r.clone()].to_string();
        let got: Vec<String> = blocks(src)
            .iter()
            .map(|b| match b {
                Block::Text(r) => format!("T:{}", text(r)),
                Block::Item(m, d, r) => format!("{m}{d}:{}", text(r)),
                Block::Code(r) => format!("C:{}", text(r)),
            })
            .collect();
        assert_eq!(got, ["T:Intro\nmore", "•0:one", "•0:two\n  still two", "1.0:first", "C:ls -la\n\ncd /", "T:end"]);
    }

    #[test]
    fn never_panics_on_a_cut_off_answer() {
        let src = "Żółć **b `c` [l](https://a.pl) ** _x_ \\\n- *i\n```py\nprint('ą')\n``` https://x.pl/ą # `";
        for (i, _) in src.char_indices() {
            for streaming in [true, false] {
                for b in blocks(&src[..i]) {
                    if let Block::Text(r) | Block::Item(_, _, r) = b {
                        inline(&src[..i], r, streaming);
                    }
                }
            }
        }
    }
}
