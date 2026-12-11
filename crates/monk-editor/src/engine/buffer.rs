//! The note's text as a rope. Positions are byte offsets, as everywhere
//! else in Monk, always on `char` boundaries. Only `\n` ends a line; a
//! `\r` before it belongs to the line break, so a CRLF note is shown
//! without it and saved back byte for byte.

use ropey::{Rope, RopeSlice};
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

use super::EditError;
use super::change::ChangeSet;
use crate::Change;

/// The note's text, as a rope.
#[derive(Debug, Clone)]
pub struct Buffer {
    rope: Rope,
    /// Bumped by every change.
    rev: u64,
}

impl Buffer {
    /// A buffer holding `text`.
    pub fn new(text: &str) -> Buffer {
        Buffer {
            rope: Rope::from_str(text),
            rev: 0,
        }
    }

    /// The rope itself, to read it in chunks.
    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// A number bumped by every change: equal numbers, equal text.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Length in bytes.
    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    /// No text at all.
    pub fn is_empty(&self) -> bool {
        self.rope.len_bytes() == 0
    }

    /// Whether the text is `text`, without copying the rope.
    pub fn is(&self, text: &str) -> bool {
        self.rope == text
    }

    /// Lines, counting the empty one after a final `\n`.
    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// The line `byte` is on.
    pub fn line_of(&self, byte: usize) -> usize {
        self.rope.byte_to_line(byte.min(self.len()))
    }

    /// Where line `line` starts (the text's end past the last line).
    pub fn line_start(&self, line: usize) -> usize {
        if line >= self.line_count() {
            return self.len();
        }
        self.rope.line_to_byte(line)
    }

    /// Where line `line`'s text ends: before its `\n` (and a `\r` before
    /// that).
    pub fn line_end(&self, line: usize) -> usize {
        if line >= self.line_count() {
            return self.len();
        }
        let next = self.line_start(line + 1);
        let start = self.line_start(line);
        let mut end = next;
        if end > start && self.byte(end - 1) == Some(b'\n') {
            end -= 1;
            if end > start && self.byte(end - 1) == Some(b'\r') {
                end -= 1;
            }
        }
        end
    }

    /// Line `line` without its line break.
    pub fn line_text(&self, line: usize) -> String {
        self.slice(self.line_start(line), self.line_end(line))
    }

    /// Bytes `from..to` as a string, each end moved back to a `char`
    /// boundary and into the text.
    pub fn slice(&self, from: usize, to: usize) -> String {
        let (from, to) = (self.floor(from), self.floor(to));
        if from >= to {
            return String::new();
        }
        self.rope.byte_slice(from..to).to_string()
    }

    fn byte(&self, at: usize) -> Option<u8> {
        (at < self.len()).then(|| self.rope.byte(at))
    }

    /// The character starting at `at`, if any.
    pub fn char_at(&self, at: usize) -> Option<char> {
        if at >= self.len() {
            return None;
        }
        Some(self.rope.char(self.rope.byte_to_char(at)))
    }

    /// The character ending at `at`, if any.
    pub fn char_before(&self, at: usize) -> Option<char> {
        if at == 0 || at > self.len() {
            return None;
        }
        Some(self.rope.char(self.rope.byte_to_char(at) - 1))
    }

    /// The `char` boundary at or before `at`.
    pub fn floor(&self, at: usize) -> usize {
        let at = at.min(self.len());
        self.rope.char_to_byte(self.rope.byte_to_char(at))
    }

    /// `at` as a caret position: on a grapheme boundary (never inside a
    /// letter with its accents or an emoji sequence) and never inside a
    /// line break.
    pub fn clamp(&self, at: usize) -> usize {
        let at = self.floor(at);
        let line = self.line_of(at);
        let (start, end) = (self.line_start(line), self.line_end(line));
        let at = at.clamp(start, end);
        let slice = self.rope.byte_slice(start..end);
        let local = at - start;
        if is_grapheme_boundary(slice, local) {
            at
        } else {
            start + prev_grapheme_boundary(slice, local)
        }
    }

    /// The caret position after the grapheme at `at`; the next line's
    /// start at the end of a line.
    pub fn next_grapheme(&self, at: usize) -> usize {
        let line = self.line_of(at);
        let (start, end) = (self.line_start(line), self.line_end(line));
        if at >= end {
            return if line + 1 < self.line_count() {
                self.line_start(line + 1)
            } else {
                self.len()
            };
        }
        start + next_grapheme_boundary(self.rope.byte_slice(start..end), at - start)
    }

    /// The caret position before the grapheme that ends at `at`; the
    /// previous line's end at the start of a line.
    pub fn prev_grapheme(&self, at: usize) -> usize {
        let line = self.line_of(at);
        let start = self.line_start(line);
        if at <= start {
            return if line == 0 {
                0
            } else {
                self.line_end(line - 1)
            };
        }
        let end = self.line_end(line);
        let at = at.min(end);
        start + prev_grapheme_boundary(self.rope.byte_slice(start..end), at - start)
    }

    /// The note's line break: `\r\n` when its first line ends with one,
    /// else `\n`. New lines are written with it, so a CRLF note stays one.
    pub fn eol(&self) -> &'static str {
        if self.line_count() > 1 && self.line_end(0) + 2 == self.line_start(1) {
            "\r\n"
        } else {
            "\n"
        }
    }

    /// `text` with its line breaks (`\r\n`, `\r` or `\n`) written as
    /// this note's.
    pub fn with_eol(&self, text: &str) -> String {
        let unix = text.replace("\r\n", "\n").replace('\r', "\n");
        match self.eol() {
            "\n" => unix,
            eol => unix.replace('\n', eol),
        }
    }

    /// Whether `change` can be made to this text: inside it, not
    /// backwards, on `char` boundaries.
    pub fn check(&self, change: &Change) -> Result<(), EditError> {
        let (from, to, len) = (change.from, change.to, self.len());
        if from > to {
            return Err(EditError::Reversed { from, to });
        }
        if to > len {
            return Err(EditError::OutOfRange { from, to, len });
        }
        for at in [from, to] {
            if self.floor(at) != at {
                return Err(EditError::NotCharBoundary { at });
            }
        }
        Ok(())
    }

    /// Apply a change set made against this text (checked: every change
    /// passed [`Buffer::check`]).
    pub(crate) fn apply(&mut self, cs: &ChangeSet) {
        // From the end, so earlier offsets stay valid.
        for c in cs.changes().iter().rev() {
            let from = self.rope.byte_to_char(c.from);
            let to = self.rope.byte_to_char(c.to);
            if from < to {
                self.rope.remove(from..to);
            }
            if !c.insert.is_empty() {
                self.rope.insert(from, &c.insert);
            }
        }
        self.rev += 1;
    }
}

/// Whether byte `at` of `slice` is a grapheme boundary. The cursor reads
/// the rope's own chunks: nothing is copied, however long the line.
fn is_grapheme_boundary(slice: RopeSlice<'_>, at: usize) -> bool {
    let (mut chunk, mut chunk_start, _, _) = slice.chunk_at_byte(at);
    let mut gc = GraphemeCursor::new(at, slice.len_bytes(), true);
    loop {
        match gc.is_boundary(chunk, chunk_start) {
            Ok(b) => return b,
            Err(GraphemeIncomplete::PreContext(n)) => {
                let (ctx, ctx_start, _, _) = slice.chunk_at_byte(n - 1);
                gc.provide_context(ctx, ctx_start);
            }
            Err(GraphemeIncomplete::PrevChunk) if chunk_start > 0 => {
                (chunk, chunk_start, _, _) = slice.chunk_at_byte(chunk_start - 1);
            }
            Err(_) => return true,
        }
    }
}

/// The grapheme boundary after byte `at` of `slice` (its end at the end).
fn next_grapheme_boundary(slice: RopeSlice<'_>, at: usize) -> usize {
    let len = slice.len_bytes();
    let (mut chunk, mut chunk_start, _, _) = slice.chunk_at_byte(at);
    let mut gc = GraphemeCursor::new(at, len, true);
    loop {
        match gc.next_boundary(chunk, chunk_start) {
            Ok(b) => return b.unwrap_or(len),
            Err(GraphemeIncomplete::NextChunk) if chunk_start + chunk.len() < len => {
                chunk_start += chunk.len();
                chunk = slice.chunk_at_byte(chunk_start).0;
            }
            Err(GraphemeIncomplete::PreContext(n)) => {
                let (ctx, ctx_start, _, _) = slice.chunk_at_byte(n - 1);
                gc.provide_context(ctx, ctx_start);
            }
            Err(_) => return len,
        }
    }
}

/// The grapheme boundary before byte `at` of `slice` (0 at the start).
fn prev_grapheme_boundary(slice: RopeSlice<'_>, at: usize) -> usize {
    let (mut chunk, mut chunk_start, _, _) = slice.chunk_at_byte(at);
    let mut gc = GraphemeCursor::new(at, slice.len_bytes(), true);
    loop {
        match gc.prev_boundary(chunk, chunk_start) {
            Ok(b) => return b.unwrap_or(0),
            Err(GraphemeIncomplete::PrevChunk) if chunk_start > 0 => {
                (chunk, chunk_start, _, _) = slice.chunk_at_byte(chunk_start - 1);
            }
            Err(GraphemeIncomplete::PreContext(n)) => {
                let (ctx, ctx_start, _, _) = slice.chunk_at_byte(n - 1);
                gc.provide_context(ctx, ctx_start);
            }
            Err(_) => return 0,
        }
    }
}

impl std::fmt::Display for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for chunk in self.rope.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_end_before_their_break() {
        let b = Buffer::new("one\r\ntwo\n\nlast");
        assert_eq!(b.line_count(), 4);
        assert_eq!(b.line_text(0), "one");
        assert_eq!(b.line_end(0), 3);
        assert_eq!(b.line_start(1), 5);
        assert_eq!(b.line_text(2), "");
        assert_eq!(b.line_text(3), "last");
        assert_eq!(Buffer::new("a\n").line_count(), 2);
        assert_eq!(b.clamp(4), 3, "never between \\r and \\n");
    }

    #[test]
    fn graphemes_and_line_breaks() {
        let b = Buffer::new("e\u{301}x\r\n👍🏽");
        assert_eq!(b.next_grapheme(0), 3, "e + combining accent");
        assert_eq!(b.next_grapheme(4), 6, "over CRLF");
        assert_eq!(b.prev_grapheme(6), 4);
        assert_eq!(b.next_grapheme(6), b.len(), "emoji with a skin tone");
        assert_eq!(b.prev_grapheme(b.len()), 6);
        assert_eq!(b.prev_grapheme(0), 0);
    }

    #[test]
    fn changes_apply_like_strings() {
        let mut b = Buffer::new("one two three");
        let cs = [Change::new(0, 3, "1"), Change::new(8, 13, "3")];
        b.apply(&ChangeSet::new(cs.to_vec()));
        assert!(b.is("1 two 3"));
        assert_eq!(b.rev(), 1);
        assert_eq!(b.to_string(), "1 two 3");
    }
}
