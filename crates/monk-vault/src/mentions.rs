//! Unlinked mentions: a note's title, file name or aliases written in
//! other notes' text without a link, and the patches that link them.

use std::sync::LazyLock;

use monk_core::Note;
use regex::Regex;
use serde::Serialize;

use crate::parse::{INLINE_CODE, MD_LINK, WIKILINK, frontmatter_block};
use crate::{Patch, Resolver, Target};

static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z][A-Za-z0-9+.-]*://\S+").expect("valid regex"));
static ANY_MD_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!?\[[^\]\n]*\]\([^)\n]*\)").expect("valid regex"));
static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#[\p{L}\p{N}_/-]+").expect("valid regex"));

/// A note's name written in another note without a link.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mention {
    /// The note the mention is in.
    pub path: String,
    /// Line in the file, from 1.
    pub line: usize,
    /// Byte range in the file: where the words start.
    pub start: usize,
    /// Where they end (exclusive), in bytes.
    pub end: usize,
    /// The words as written.
    pub text: String,
    /// The line, trimmed, for context.
    pub context: String,
}

/// `text` with everything that cannot hold a mention (frontmatter, code,
/// `%%comments%%`, links, URLs, tags) replaced by spaces, byte for byte,
/// so offsets stay those of `text`.
fn mask(text: &str) -> Vec<u8> {
    let mut out = text.as_bytes().to_vec();
    let blank = |r: std::ops::Range<usize>, out: &mut Vec<u8>| {
        for b in &mut out[r] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };
    let body_start = frontmatter_block(text).map_or(0, |(_, body)| {
        body.as_ptr() as usize - text.as_ptr() as usize
    });
    blank(0..body_start, &mut out);
    let mut at = body_start;
    let mut fence: Option<&str> = None;
    for line in text[body_start..].split_inclusive('\n') {
        let range = at..at + line.len();
        at += line.len();
        let trimmed = line.trim_start();
        let marker = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m));
        match (fence, marker) {
            (None, Some(m)) => {
                fence = Some(m);
                blank(range, &mut out);
            }
            (Some(open), Some(m)) if open == m => {
                fence = None;
                blank(range, &mut out);
            }
            (Some(_), _) => blank(range, &mut out),
            (None, None) => {
                for re in [
                    &*INLINE_CODE,
                    &*WIKILINK,
                    &*MD_LINK,
                    &*ANY_MD_LINK,
                    &*URL,
                    &*TAG,
                ] {
                    for m in re.find_iter(line) {
                        blank(range.start + m.start()..range.start + m.end(), &mut out);
                    }
                }
            }
        }
    }
    // `%%comments%%`, which may span lines.
    let masked = String::from_utf8_lossy(&out).into_owned();
    let marks: Vec<usize> = masked.match_indices("%%").map(|(i, _)| i).collect();
    let mut i = 0;
    while i < marks.len() {
        let end = marks.get(i + 1).map_or(out.len(), |e| e + 2);
        blank(marks[i]..end, &mut out);
        i += 2;
    }
    out
}

/// The names a mention of `note` may use: its title, file name and
/// aliases (two characters or more), longest first.
fn names(note: &Note) -> Vec<String> {
    let mut names: Vec<String> = std::iter::once(note.title.clone())
        .chain(std::iter::once(note.id.basename().to_owned()))
        .chain(note.aliases.iter().cloned())
        .map(|n| n.trim().to_owned())
        .filter(|n| n.chars().count() >= 2)
        .collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
}

/// Unlinked mentions of `note` in the other notes, whose full texts
/// `read(path)` gives. Matches ignore case and must stand as whole words.
pub fn find_mentions(
    note: &Note,
    notes: &[Note],
    mut read: impl FnMut(&str) -> Option<String>,
) -> Vec<Mention> {
    let names = names(note);
    if names.is_empty() {
        return Vec::new();
    }
    let alternatives: Vec<String> = names.iter().map(|n| regex::escape(n)).collect();
    let Ok(re) = Regex::new(&format!("(?i){}", alternatives.join("|"))) else {
        return Vec::new();
    };
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = Vec::new();
    for other in notes.iter().filter(|n| n.id != note.id) {
        let Some(text) = read(&other.path) else {
            continue;
        };
        let masked = mask(&text);
        let masked = String::from_utf8_lossy(&masked);
        for m in re.find_iter(&masked) {
            let (start, end) = (m.start(), m.end());
            if word(text[..start].chars().next_back()) || word(text[end..].chars().next()) {
                continue;
            }
            let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i);
            out.push(Mention {
                path: other.path.clone(),
                line: text[..start].matches('\n').count() + 1,
                start,
                end,
                text: text[start..end].to_owned(),
                context: text[line_start..line_end].trim().to_owned(),
            });
        }
    }
    out
}

/// Patches that turn `mentions` (all in notes whose texts `read` gives)
/// into links to `note`: `[[Name]]` when the words are its name as
/// written, else `[[Name|words]]`. The name is the shortest one that still
/// reaches the note.
pub fn link_mentions(
    note: &Note,
    notes: &[Note],
    mentions: &[Mention],
    mut read: impl FnMut(&str) -> Option<String>,
) -> Vec<Patch> {
    let resolver = Resolver::new(notes);
    let short = note.id.basename();
    let name = match resolver.resolve(short) {
        Target::Note(id) if id == note.id => short.to_owned(),
        _ => note.id.as_str().to_owned(),
    };
    let mut paths: Vec<&str> = mentions.iter().map(|m| m.path.as_str()).collect();
    paths.dedup();
    let mut patches = Vec::new();
    for path in paths {
        let Some(text) = read(path) else {
            continue;
        };
        let mut new = text.clone();
        let mut these: Vec<&Mention> = mentions.iter().filter(|m| m.path == path).collect();
        these.sort_by_key(|m| std::cmp::Reverse(m.start));
        for m in these {
            if new.get(m.start..m.end) != Some(m.text.as_str()) {
                continue;
            }
            let link = if m.text == name {
                format!("[[{name}]]")
            } else {
                format!("[[{name}|{}]]", m.text)
            };
            new.replace_range(m.start..m.end, &link);
        }
        if new != text {
            patches.push(Patch::new(path, &text, new));
        }
    }
    patches
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::parse_note;

    #[test]
    fn mentions_skip_links_code_and_comments() {
        let files = [
            (
                "Books/Dune.md",
                "---\naliases: [Arrakis Saga]\n---\n# Dune\nThe novel.",
            ),
            (
                "Essay.md",
                "---\nabout: Dune\n---\nI loved dune. Also [[Dune]] and [the book](Books/Dune.md).\n`Dune` in code, #dune tag, Dunes and Dune-like.\n%% Dune hidden %%\n```\nDune\n```\nThe arrakis saga: DUNE!",
            ),
            ("Other.md", "Nothing here. https://example.org/Dune"),
        ];
        let notes: Vec<Note> = files
            .iter()
            .map(|(p, t)| parse_note(Path::new(p), t))
            .collect();
        let read = |p: &str| files.iter().find(|f| f.0 == p).map(|f| f.1.to_owned());
        let found = find_mentions(&notes[0], &notes, read);
        let got: Vec<_> = found.iter().map(|m| (m.line, m.text.as_str())).collect();
        // `Dune-like` counts: `-` is not part of a word.
        assert_eq!(
            got,
            [(4, "dune"), (5, "Dune"), (10, "arrakis saga"), (10, "DUNE")]
        );
        assert_eq!(
            found[0].context,
            "I loved dune. Also [[Dune]] and [the book](Books/Dune.md)."
        );

        let patches = link_mentions(&notes[0], &notes, &found, read);
        assert_eq!(patches.len(), 1);
        let text = &patches[0].new_text;
        assert!(text.contains("I loved [[Dune|dune]]. Also [[Dune]]"));
        assert!(text.contains("and [[Dune]]-like."));
        assert!(text.contains("The [[Dune|arrakis saga]]: [[Dune|DUNE]]!"));
        let relinked = parse_note(Path::new("Essay.md"), text);
        assert!(
            find_mentions(&notes[0], &[notes[0].clone(), relinked], |_| Some(
                text.clone()
            ))
            .is_empty()
        );
    }
}
