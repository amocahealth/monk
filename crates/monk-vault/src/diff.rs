//! Line diffs for previews: every change Monk proposes is shown as unified
//! diff hunks before it is written.

use serde::Serialize;
use similar::{ChangeTag, TextDiff};

/// Lines of unchanged context around each change.
pub const CONTEXT: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "text", rename_all = "lowercase")]
pub enum DiffLine {
    Context(String),
    Removed(String),
    Added(String),
}

/// One `@@ -old_start,old_len +new_start,new_len @@` block; line numbers
/// are 1-based.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hunk {
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
    pub lines: Vec<DiffLine>,
}

impl Hunk {
    /// Lines added and lines removed, as `(added, removed)`.
    pub fn counts(&self) -> (usize, usize) {
        self.lines.iter().fold((0, 0), |(a, r), l| match l {
            DiffLine::Added(_) => (a + 1, r),
            DiffLine::Removed(_) => (a, r + 1),
            DiffLine::Context(_) => (a, r),
        })
    }

    /// The hunk's lines with their line numbers: the old number for a
    /// removed line, the new one otherwise.
    pub fn numbered(&self) -> Vec<(usize, &DiffLine)> {
        let (mut old, mut new) = (self.old_start, self.new_start);
        self.lines
            .iter()
            .map(|l| match l {
                DiffLine::Removed(_) => {
                    old += 1;
                    (old - 1, l)
                }
                DiffLine::Added(_) => {
                    new += 1;
                    (new - 1, l)
                }
                DiffLine::Context(_) => {
                    old += 1;
                    new += 1;
                    (new - 1, l)
                }
            })
            .collect()
    }
}

/// The hunks that turn `old` into `new`, with [`CONTEXT`] lines around
/// each change. Empty when the texts are equal. Line endings (`\n` or
/// `\r\n`) are not part of the line text.
pub fn line_diff(old: &str, new: &str) -> Vec<Hunk> {
    let diff = TextDiff::from_lines(old, new);
    diff.grouped_ops(CONTEXT)
        .iter()
        .map(|group| {
            let (first, last) = (&group[0], &group[group.len() - 1]);
            let old_range = first.old_range().start..last.old_range().end;
            let new_range = first.new_range().start..last.new_range().end;
            let lines = group
                .iter()
                .flat_map(|op| diff.iter_changes(op))
                .map(|c| {
                    let text = c.value().trim_end_matches(['\n', '\r']).to_owned();
                    match c.tag() {
                        ChangeTag::Equal => DiffLine::Context(text),
                        ChangeTag::Delete => DiffLine::Removed(text),
                        ChangeTag::Insert => DiffLine::Added(text),
                    }
                })
                .collect();
            Hunk {
                old_start: old_range.start + 1,
                old_len: old_range.len(),
                new_start: new_range.start + 1,
                new_len: new_range.len(),
                lines,
            }
        })
        .collect()
}

/// Apply a unified diff (`@@ -a,b +c,d @@` hunks of ` `, `-` and `+`
/// lines; `---`/`+++` headers and `\ No newline` markers are ignored) to
/// `old`. Each hunk's old lines (context and removed) must occur in `old`:
/// at the line the header names, else at the nearest place they match.
/// Hunks apply in order and may not overlap. Line endings follow `old`.
pub fn apply_unified(old: &str, diff: &str) -> Result<String, String> {
    let crlf = old.contains("\r\n");
    let ends_nl = old.is_empty() || old.ends_with('\n');
    let mut lines: Vec<String> = old
        .lines()
        .map(|l| l.trim_end_matches('\r').to_owned())
        .collect();
    struct H {
        start: usize,
        from: Vec<String>,
        to: Vec<String>,
    }
    let mut hunks: Vec<H> = Vec::new();
    for raw in diff.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("@@") {
            let start = rest
                .trim()
                .strip_prefix('-')
                .and_then(|r| r.split([',', ' ']).next())
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or(1);
            hunks.push(H {
                start,
                from: vec![],
                to: vec![],
            });
            continue;
        }
        let Some(h) = hunks.last_mut() else {
            continue; // headers before the first hunk
        };
        if line.starts_with("--- ") || line.starts_with("+++ ") {
            continue;
        }
        if line.starts_with('\\') {
            continue;
        }
        match line.chars().next() {
            Some('+') => h.to.push(line[1..].to_owned()),
            Some('-') => h.from.push(line[1..].to_owned()),
            Some(' ') => {
                h.from.push(line[1..].to_owned());
                h.to.push(line[1..].to_owned());
            }
            // A blank line in a hunk is an empty context line.
            None => {
                h.from.push(String::new());
                h.to.push(String::new());
            }
            Some(_) => return Err(format!("not a diff line: {line:?}")),
        }
    }
    if hunks.is_empty() {
        return Err("no @@ hunks in the diff".into());
    }
    let mut floor = 0; // hunks apply in order, after the previous one
    let mut shift: isize = 0;
    for (i, h) in hunks.iter().enumerate() {
        let n = h.from.len();
        let fits = |at: usize| at + n <= lines.len() && lines[at..at + n] == h.from[..];
        let want = (h.start.max(1) - 1).saturating_add_signed(shift).max(floor);
        let at = if n == 0 {
            Some(want.min(lines.len()))
        } else {
            (0..=lines.len().saturating_sub(n))
                .filter(|&at| at >= floor && fits(at))
                .min_by_key(|&at| at.abs_diff(want))
        };
        let Some(at) = at else {
            return Err(format!("hunk {} does not match the note's text", i + 1));
        };
        lines.splice(at..at + n, h.to.iter().cloned());
        floor = at + h.to.len();
        shift += h.to.len() as isize - n as isize;
    }
    let sep = if crlf { "\r\n" } else { "\n" };
    let mut out = lines.join(sep);
    if ends_nl && !out.is_empty() {
        out.push_str(sep);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(hunks: &[Hunk]) -> String {
        let mut out = String::new();
        for h in hunks {
            out.push_str(&format!(
                "@@ -{},{} +{},{} @@\n",
                h.old_start, h.old_len, h.new_start, h.new_len
            ));
            for (n, l) in h.numbered() {
                let (sign, text) = match l {
                    DiffLine::Context(t) => (' ', t),
                    DiffLine::Removed(t) => ('-', t),
                    DiffLine::Added(t) => ('+', t),
                };
                out.push_str(&format!("{n}{sign}{text}\n"));
            }
        }
        out
    }

    #[test]
    fn insert_delete_and_change() {
        assert!(line_diff("a\nb\n", "a\nb\n").is_empty());
        // An inserted line does not misalign the rest.
        assert_eq!(
            render(&line_diff("a\nb\nc\n", "a\nNEW\nb\nc\n")),
            "@@ -1,3 +1,4 @@\n1 a\n2+NEW\n3 b\n4 c\n"
        );
        assert_eq!(
            render(&line_diff("a\nb\nc\n", "a\nc\n")),
            "@@ -1,3 +1,2 @@\n1 a\n2-b\n2 c\n"
        );
        assert_eq!(
            render(&line_diff("one\r\ntwo\r\n", "one\r\nTWO\r\n")),
            "@@ -1,2 +1,2 @@\n1 one\n2-two\n2+TWO\n"
        );
    }

    #[test]
    fn far_apart_changes_are_separate_hunks() {
        let old: String = (1..=20).map(|i| format!("{i}\n")).collect();
        let new: String = (1..=20)
            .map(|i| match i {
                2 => "two\n".to_owned(),
                19 => "nineteen\n".to_owned(),
                i => format!("{i}\n"),
            })
            .collect();
        let hunks = line_diff(&old, &new);
        assert_eq!(hunks.len(), 2);
        assert_eq!((hunks[1].old_start, hunks[1].new_start), (16, 16));
        assert_eq!(hunks[0].counts(), (1, 1));
    }

    #[test]
    fn unified_diffs_apply() {
        let old = "# T\na\nb\nc\n";
        let d = "--- a/T.md\n+++ b/T.md\n@@ -2,3 +2,3 @@\n a\n-b\n+B\n c\n";
        assert_eq!(apply_unified(old, d).unwrap(), "# T\na\nB\nc\n");
        // A wrong line number still finds the unique match.
        let d = "@@ -9,1 +9,2 @@\n c\n+d\n";
        assert_eq!(apply_unified(old, d).unwrap(), "# T\na\nb\nc\nd\n");
        // Two hunks; CRLF kept.
        let crlf = "x\r\ny\r\nz\r\n";
        let d = "@@ -1 +1 @@\n-x\n+X\n@@ -3 +3 @@\n-z\n+Z\n";
        assert_eq!(apply_unified(crlf, d).unwrap(), "X\r\ny\r\nZ\r\n");
        assert!(apply_unified(old, "@@ -1 +1 @@\n-nope\n+x\n").is_err());
        assert!(apply_unified(old, "just text").is_err());
        // Insert into an empty note.
        assert_eq!(
            apply_unified("", "@@ -0,0 +1 @@\n+hello\n").unwrap(),
            "hello\n"
        );
    }
}
