//! Fuzzy matching of user input against names.

/// Damerau-Levenshtein distance between two words.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// The smaller distance to either the whole name or its prefix of the same length.
fn typo_distance(q: &[char], n: &[char]) -> usize {
    let part = distance(q, &n[..n.len().min(q.len())]);
    distance(q, n).min(part)
}

/// Scores how well `query` matches `name`. Lower is better, `None` means no match.
pub fn match_score(query: &str, name: &str) -> Option<usize> {
    let (query, name) = (query.trim().to_lowercase(), name.to_lowercase());
    if query.is_empty() {
        return Some(20);
    }
    if query == name {
        return Some(0);
    }
    if name.starts_with(&query) {
        return Some(10);
    }
    if name.split([' ', '-', '.']).any(|w| w.starts_with(&query)) {
        return Some(15);
    }
    let (q, n): (Vec<char>, Vec<char>) = (query.chars().collect(), name.chars().collect());
    if q.len() > 1 && name.contains(&query) {
        return Some(30);
    }
    let allowed = match q.len() {
        0..=2 => 0,
        3..=4 => 1,
        _ => 2,
    };
    let wrong = typo_distance(&q, &n);
    if wrong <= allowed {
        return Some(40 + wrong * 5);
    }
    // Subsequence match, such as "brt" for "brightness".
    let mut rest = n.iter();
    if q.len() > 1 && n.first() == q.first() && q.iter().all(|c| rest.any(|m| m == c)) {
        return Some(55 + n.len().min(30));
    }
    None
}

/// The closest name, regardless of the distance.
pub fn nearest<'a>(query: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let q: Vec<char> = query.to_lowercase().chars().collect();
    names.min_by_key(|n| distance(&q, &n.chars().collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_of_fits() {
        let f = |q, n| match_score(q, n).unwrap_or(999);
        assert!(f("vol", "vol") < f("vo", "vol"));
        assert!(f("br", "brightness") < f("bight", "brightness"));
        assert!(f("code", "Visual Studio Code") < 20);
    }

    #[test]
    fn forgives_typos() {
        for (q, n) in [
            ("brigthness", "brightness"),
            ("brihgt", "brightness"),
            ("shutdwon", "shutdown"),
            ("lcok", "lock"),
            ("firefix", "Firefox"),
        ] {
            assert!(match_score(q, n).is_some(), "{q}");
        }
        for (q, n) in [("xy", "vol"), ("cat", "lock"), ("banana", "battery")] {
            assert!(match_score(q, n).is_none(), "{q}");
        }
    }

    #[test]
    fn finds_the_nearest() {
        assert_eq!(nearest("volxyz", ["lock", "vol", "sleep"].into_iter()), Some("vol"));
    }
}
