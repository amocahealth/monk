//! Snippets, as completions and VS Code snippet files write them: `$1`,
//! `${1:default}`, `${1|one,two|}`, `$0` for the end, `$NAME` and
//! `${NAME:default}` for variables, `\$`, `\}` and `\\` for the characters
//! themselves. A snippet becomes its text and its tab stops.

use std::ops::Range;

/// A snippet ready to insert.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snippet {
    /// The text to insert.
    pub text: String,
    /// Its tab stops in the order Tab visits them (`$0` last), each the
    /// byte ranges in `text` that stop shares (one cursor each).
    pub stops: Vec<Vec<Range<usize>>>,
}

/// Parse `src`. What is not snippet syntax is text, so this never fails.
pub fn parse(src: &str) -> Snippet {
    let mut p = Parser {
        s: src.as_bytes(),
        src,
        i: 0,
        text: String::new(),
        found: Vec::new(),
    };
    p.body(false);
    let mut indices: Vec<u32> = p.found.iter().map(|(n, _)| *n).collect();
    indices.sort_unstable_by_key(|&n| (n == 0, n));
    indices.dedup();
    let stops = indices
        .into_iter()
        .map(|n| {
            p.found
                .iter()
                .filter(|(m, _)| *m == n)
                .map(|(_, r)| r.clone())
                .collect()
        })
        .collect();
    Snippet {
        text: p.text,
        stops,
    }
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    text: String,
    found: Vec<(u32, Range<usize>)>,
}

impl Parser<'_> {
    /// Text and stops up to the end, or to a `}` when `nested`.
    fn body(&mut self, nested: bool) {
        while self.i < self.s.len() {
            match self.s[self.i] {
                b'}' if nested => return,
                b'\\' if matches!(self.s.get(self.i + 1), Some(b'$' | b'}' | b'\\')) => {
                    self.text.push(char::from(self.s[self.i + 1]));
                    self.i += 2;
                }
                b'$' => {
                    if !self.dollar() {
                        self.text.push('$');
                        self.i += 1;
                    }
                }
                _ => {
                    let c = self.src[self.i..].chars().next().unwrap_or('\u{fffd}');
                    self.text.push(c);
                    self.i += c.len_utf8().max(1);
                }
            }
        }
    }

    fn number(&mut self) -> Option<u32> {
        let start = self.i;
        while self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
            self.i += 1;
        }
        if self.i == start {
            return None;
        }
        self.src[start..self.i].parse().ok()
    }

    fn name(&mut self) -> Option<&str> {
        let start = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            self.i += 1;
        }
        (self.i > start && !self.s[start].is_ascii_digit()).then(|| &self.src[start..self.i])
    }

    /// A `$...` at `self.i`; false (nothing read) if it is a plain `$`.
    fn dollar(&mut self) -> bool {
        let at = self.i;
        self.i += 1;
        if let Some(n) = self.number() {
            let here = self.text.len();
            self.found.push((n, here..here));
            return true;
        }
        if self.name().is_some() {
            // A variable with no value here: nothing.
            return true;
        }
        if self.s.get(self.i) != Some(&b'{') {
            self.i = at;
            return false;
        }
        self.i += 1;
        let start = self.text.len();
        if let Some(n) = self.number() {
            match self.s.get(self.i) {
                Some(b'}') => self.i += 1,
                Some(b':') => {
                    self.i += 1;
                    self.body(true);
                    self.i += 1;
                }
                Some(b'|') => {
                    self.i += 1;
                    let end = self.src[self.i..].find("|}").map(|e| self.i + e);
                    let Some(end) = end else {
                        self.i = at;
                        self.text.truncate(start);
                        return false;
                    };
                    let first = self.src[self.i..end].split(',').next().unwrap_or("");
                    self.text.push_str(&first.replace("\\,", ","));
                    self.i = end + 2;
                }
                _ => {
                    self.i = at;
                    return false;
                }
            }
            self.found.push((n, start..self.text.len()));
            return true;
        }
        if self.name().is_some() {
            match self.s.get(self.i) {
                Some(b'}') => self.i += 1,
                Some(b':') => {
                    self.i += 1;
                    self.body(true);
                    self.i += 1;
                }
                // `${NAME/regex/format/}`: no value here, skip to `}`.
                _ => match self.src[self.i..].find('}') {
                    Some(e) => self.i += e + 1,
                    None => {
                        self.i = at;
                        return false;
                    }
                },
            }
            return true;
        }
        self.i = at;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_placeholders_and_choices() {
        let s = parse("fn ${1:name}(${2:arg}: ${3|u8,u16|}) {\n    $0\n}");
        assert_eq!(s.text, "fn name(arg: u8) {\n    \n}");
        assert_eq!(s.stops.len(), 4);
        assert_eq!(&s.text[s.stops[0][0].clone()], "name");
        assert_eq!(&s.text[s.stops[2][0].clone()], "u8");
        let end = s.stops[3][0].clone();
        assert_eq!(end.start, s.text.find("\n}").unwrap(), "$0 is last");
    }

    #[test]
    fn mirrors_nesting_escapes_and_variables() {
        let s = parse("${1:a${2:b}c} $1 \\$x \\} $TM_FILENAME ${FOO:dflt} $ ${x");
        assert_eq!(s.text, "abc  $x }  dflt $ ${x");
        assert_eq!(s.stops[0].len(), 2, "$1 appears twice: two cursors");
        assert_eq!(&s.text[s.stops[0][0].clone()], "abc");
        assert_eq!(&s.text[s.stops[1][0].clone()], "b");
        let plain = parse("println!(\"{}\", x)");
        assert_eq!(plain.text, "println!(\"{}\", x)");
        assert!(plain.stops.is_empty());
    }
}
