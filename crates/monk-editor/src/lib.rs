//! Monk's editor model, free of any GUI code.
//!
//! The desktop app ([`monk-desktop`]) draws a note as a column of
//! [`Block`]s: every block but the one being edited is rendered (see
//! [`render`]), and the one being edited is its Markdown source. Everything
//! that decides *what* the editor shows or how an edit changes the text
//! lives here, so it is tested without a window:
//!
//! - [`blocks`]: split a note into blocks, move, duplicate, delete and
//!   "turn into" blocks, toggle tasks. Every edit is a [`Change`].
//! - [`render`]: a block as a small tree of [`render::Node`]s and
//!   [`render::Inline`]s with Obsidian syntax (wikilinks, embeds, tags,
//!   highlights, callouts, tasks).
//! - [`slash`]: the `/` menu, `[[` and `#` completion triggers.
//! - [`fuzzy`]: scoring for the quick switcher.
//! - [`link`], [`path`]: small helpers.
//! - [`engine`]: the source editor: a rope, any number of cursors, undo,
//!   Markdown syntax with tree-sitter, and the lines the view draws.
//! - [`source`]: whole-note source mode over a textarea, with the engine
//!   as its model (undo, Vim).
//!
//! All offsets are byte offsets into the note's text, always on `char`
//! boundaries.
//!
//! [`monk-desktop`]: ../monk_desktop/index.html

pub mod blocks;
pub mod code;
pub mod complete;
pub mod engine;
pub mod find;
pub mod fuzzy;
pub mod highlight;
pub mod lang;
pub mod link;
pub mod math;
pub mod mermaid;
pub mod path;
pub mod render;
pub mod slash;
pub mod snippet;
pub mod source;
pub mod table;
pub mod vim;

use std::fmt;

pub use blocks::{Block, BlockKind, BlockType, blocks_of};
pub use link::LinkRef;

/// One replacement in a text: bytes `from..to` become `insert`.
#[derive(Clone, PartialEq, Eq)]
pub struct Change {
    /// Start of the replaced range.
    pub from: usize,
    /// End of the replaced range (exclusive); `from` for a pure insert.
    pub to: usize,
    /// The new text.
    pub insert: String,
}

impl Change {
    /// Replace bytes `from..to` with `insert`.
    pub fn new(from: usize, to: usize, insert: impl Into<String>) -> Change {
        Change {
            from,
            to,
            insert: insert.into(),
        }
    }

    /// `text` with this change applied.
    pub fn apply(&self, text: &str) -> String {
        apply_changes(text, std::slice::from_ref(self))
    }
}

impl fmt::Debug for Change {
    // Inserts can be whole notes; show the start only.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Change")
            .field("from", &self.from)
            .field("to", &self.to)
            .field_with("insert", |f| {
                let end = self.insert.floor_char_boundary(60);
                let more = if end < self.insert.len() { "…" } else { "" };
                write!(f, "{:?}{more}", &self.insert[..end])
            })
            .finish()
    }
}

/// The single change that turns `a` into `b` (common prefix and suffix
/// left alone), on `char` boundaries.
pub fn minimal_change(a: &str, b: &str) -> Change {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let prefix = ab.iter().zip(bb).take_while(|(x, y)| x == y).count();
    // The shared bytes are the same in both strings, so a boundary in `a`
    // is one in `b` too.
    let start = a.floor_char_boundary(prefix);
    let max_suffix = (a.len() - start).min(b.len() - start);
    let suffix = ab
        .iter()
        .rev()
        .zip(bb.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    let end_a = a.ceil_char_boundary(a.len() - suffix);
    let end_b = b.len() - (a.len() - end_a);
    Change::new(start, end_a, &b[start..end_b])
}

/// Where the caret is in `b` after an input turned `a` into `b`: just
/// after what was typed or pasted, or where text was deleted. Typing
/// inside a run of the same character is ambiguous; the caret is then put
/// at the end of the run.
pub fn caret_after(a: &str, b: &str) -> usize {
    let c = minimal_change(a, b);
    c.from + c.insert.len()
}

/// Apply non-overlapping changes, in any order, to `text`.
pub fn apply_changes(text: &str, changes: &[Change]) -> String {
    let mut sorted: Vec<&Change> = changes.iter().collect();
    sorted.sort_by_key(|c| c.from);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for c in sorted {
        out.push_str(&text[at..c.from]);
        out.push_str(&c.insert);
        at = c.to;
    }
    out.push_str(&text[at..]);
    out
}

/// Byte offset of the `units`-th UTF-16 code unit in `text` (webviews
/// report caret positions in UTF-16). Past the end gives `text.len()`.
pub fn utf16_to_byte(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (i, c) in text.char_indices() {
        if seen >= units {
            return i;
        }
        seen += c.len_utf16();
    }
    text.len()
}

/// UTF-16 length of `text[..byte]`.
pub fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text[..text.floor_char_boundary(byte)]
        .encode_utf16()
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_offsets_round_trip() {
        let t = "a😀b";
        assert_eq!(utf16_to_byte(t, 1), 1);
        assert_eq!(utf16_to_byte(t, 3), 5);
        assert_eq!(utf16_to_byte(t, 99), t.len());
        assert_eq!(byte_to_utf16(t, 5), 3);
        assert_eq!(byte_to_utf16(t, 3), 1);
    }

    #[test]
    fn caret_after_an_input() {
        assert_eq!(caret_after("see [[Du", "see [[Dun"), 9);
        assert_eq!(caret_after("a #pr b", "a #pro b"), 6);
        assert_eq!(caret_after("a #pro b", "a #pr b"), 5);
        assert_eq!(caret_after("ab", "aXYb"), 3);
        assert_eq!(caret_after("é", "éé"), "éé".len());
    }

    #[test]
    fn minimal_change_is_minimal_and_char_safe() {
        assert_eq!(minimal_change("abcdef", "abXdef"), Change::new(2, 3, "X"));
        assert_eq!(minimal_change("aa", "aaa"), Change::new(2, 2, "a"));
        assert_eq!(minimal_change("same", "same"), Change::new(4, 4, ""));
        // "é" (c3 a9) and "è" (c3 a8) share their first byte.
        let (a, b) = ("café!", "cafè!");
        let c = minimal_change(a, b);
        assert_eq!(c, Change::new(3, 5, "è"));
        assert_eq!(c.apply(a), b);
    }

    #[test]
    fn changes_apply_in_any_order() {
        let t = "one two three";
        let cs = [Change::new(8, 13, "3"), Change::new(0, 3, "1")];
        assert_eq!(apply_changes(t, &cs), "1 two 3");
    }

    #[test]
    fn debug_shortens_long_inserts() {
        let c = Change::new(0, 0, "x".repeat(100));
        let s = format!("{c:?}");
        assert!(s.contains('…') && s.len() < 120, "{s}");
    }
}
