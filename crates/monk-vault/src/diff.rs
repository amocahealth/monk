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
}
