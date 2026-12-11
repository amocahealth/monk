//! Find and replace in one file: plain text or a regular expression,
//! matching case or not, whole words or not. Matches are byte ranges, so
//! the editor can turn them into selections (one cursor per match).

use regex::{Regex, RegexBuilder};

use crate::Change;

/// At most this many matches are reported (a search for `e` in a big
/// file should not stall the editor).
pub const MAX_MATCHES: usize = 10_000;

/// What to look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// The text, or the pattern.
    pub text: String,
    /// `text` is a regular expression.
    pub regex: bool,
    /// Upper and lower case differ.
    pub case: bool,
    /// Only whole words match.
    pub whole_word: bool,
}

impl Query {
    /// A plain, case-insensitive search for `text`.
    pub fn plain(text: &str) -> Query {
        Query {
            text: text.to_owned(),
            ..Query::default()
        }
    }

    /// The query as a regular expression, or why its pattern is wrong.
    pub fn compile(&self) -> Result<Regex, String> {
        let mut pattern = if self.regex {
            self.text.clone()
        } else {
            regex::escape(&self.text)
        };
        if self.whole_word {
            pattern = format!(r"\b(?:{pattern})\b");
        }
        RegexBuilder::new(&pattern)
            .case_insensitive(!self.case)
            .multi_line(true)
            .size_limit(1 << 22)
            .build()
            .map_err(|e| e.to_string())
    }
}

/// Every non-empty match of `q` in `text`, in order (at most
/// [`MAX_MATCHES`]).
pub fn find_all(text: &str, q: &Query) -> Result<Vec<(usize, usize)>, String> {
    if q.text.is_empty() {
        return Ok(Vec::new());
    }
    let re = q.compile()?;
    Ok(re
        .find_iter(text)
        .filter(|m| !m.is_empty())
        .take(MAX_MATCHES)
        .map(|m| (m.start(), m.end()))
        .collect())
}

/// The match to go to from `pos`: the first starting at or after it
/// (wrapping to the first), or, backwards, the last ending before it.
pub fn step(matches: &[(usize, usize)], pos: usize, forward: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(if forward {
        matches.iter().position(|m| m.0 >= pos).unwrap_or(0)
    } else {
        matches
            .iter()
            .rposition(|m| m.1 < pos || (m.0 < pos && m.1 <= pos))
            .unwrap_or(matches.len() - 1)
    })
}

/// The changes that replace every match with `with` (with `$1`, `${name}`
/// standing for groups when `q` is a regex).
pub fn replace_all(text: &str, q: &Query, with: &str) -> Result<Vec<Change>, String> {
    if q.text.is_empty() {
        return Ok(Vec::new());
    }
    let re = q.compile()?;
    let mut out = Vec::new();
    for caps in re.captures_iter(text).take(MAX_MATCHES) {
        let Some(m) = caps.get(0).filter(|m| !m.is_empty()) else {
            continue;
        };
        let insert = if q.regex {
            let mut s = String::new();
            caps.expand(with, &mut s);
            s
        } else {
            with.to_owned()
        };
        out.push(Change::new(m.start(), m.end(), insert));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_case_and_word() {
        let text = "Foo foo food foo_bar";
        assert_eq!(find_all(text, &Query::plain("foo")).unwrap().len(), 4);
        let case = Query {
            case: true,
            ..Query::plain("Foo")
        };
        assert_eq!(find_all(text, &case).unwrap(), [(0, 3)]);
        let word = Query {
            whole_word: true,
            ..Query::plain("foo")
        };
        assert_eq!(find_all(text, &word).unwrap(), [(0, 3), (4, 7)]);
        assert_eq!(
            find_all("a.b", &Query::plain(".")).unwrap(),
            [(1, 2)],
            "plain text is not a pattern"
        );
    }

    #[test]
    fn regex_and_replacement_groups() {
        let q = Query {
            regex: true,
            ..Query::plain(r"(\w+)=(\d+)")
        };
        let changes = replace_all("a=1, b=22", &q, "$2:$1").unwrap();
        let got: Vec<_> = changes.iter().map(|c| c.insert.as_str()).collect();
        assert_eq!(got, ["1:a", "22:b"]);
        let bad = Query {
            regex: true,
            ..Query::plain("(")
        };
        assert!(find_all("x", &bad).is_err());
        let line_start = Query {
            regex: true,
            ..Query::plain("^x")
        };
        assert_eq!(
            find_all("x\nx", &line_start).unwrap().len(),
            2,
            "^ is per line"
        );
    }

    #[test]
    fn stepping_wraps() {
        let m = [(2, 3), (6, 7)];
        assert_eq!(step(&m, 0, true), Some(0));
        assert_eq!(step(&m, 4, true), Some(1));
        assert_eq!(step(&m, 8, true), Some(0), "wraps forward");
        assert_eq!(step(&m, 6, false), Some(0));
        assert_eq!(step(&m, 1, false), Some(1), "wraps backward");
        assert_eq!(step(&[], 0, true), None);
    }
}
