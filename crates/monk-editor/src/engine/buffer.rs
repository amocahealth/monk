//! The note's text as a rope. Positions are byte offsets, as everywhere
//! else in Monk, always on `char` boundaries. Only `\n` ends a line; a
//! `\r` before it belongs to the line break, so a CRLF note is shown
//! without it and saved back byte for byte.

use ropey::Rope;
use unicode_segmentation::GraphemeCursor;

use crate::Change;

#[derive(Debug, Clone)]
pub struct Buffer {
    rope: Rope,
    /// Bumped by every change.
    rev: u64,
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        Buffer {
            rope: Rope::from_str(text),
            rev: 0,
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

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

    pub fn slice(&self, from: usize, to: usize) -> String {
        let (from, to) = (from.min(self.len()), to.min(self.len()));
        if from >= to {
            return String::new();
        }
        self.rope.byte_slice(from..to).to_string()
    }

    fn byte(&self, at: usize) -> Option<u8> {
        (at < self.len()).then(|| self.rope.byte(at))
    }

    pub fn char_at(&self, at: usize) -> Option<char> {
        if at >= self.len() {
            return None;
        }
        Some(self.rope.char(self.rope.byte_to_char(at)))
    }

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

    /// `at` as a caret position: on a `char` boundary and never inside a
    /// line break.
    pub fn clamp(&self, at: usize) -> usize {
        let at = self.floor(at);
        let line = self.line_of(at);
        at.clamp(self.line_start(line), self.line_end(line))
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
        let text = self.line_text(line);
        let mut c = GraphemeCursor::new(at - start, text.len(), true);
        match c.next_boundary(&text, 0) {
            Ok(Some(b)) => start + b,
            _ => end,
        }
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
        let text = self.line_text(line);
        let at = (at - start).min(text.len());
        let mut c = GraphemeCursor::new(at, text.len(), true);
        match c.prev_boundary(&text, 0) {
            Ok(Some(b)) => start + b,
            _ => start,
        }
    }

    /// Byte offset of UTF-16 unit `units` of line `line` (webviews count
    /// in UTF-16), clamped to the line.
    pub fn line_utf16_to_byte(&self, line: usize, units: usize) -> usize {
        let text = self.line_text(line);
        self.line_start(line) + crate::utf16_to_byte(&text, units)
    }

    /// Apply changes made against this text (sorted, not overlapping).
    pub fn apply(&mut self, changes: &[Change]) {
        // From the end, so earlier offsets stay valid.
        for c in changes.iter().rev() {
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
        b.apply(&cs);
        assert!(b.is("1 two 3"));
        assert_eq!(b.rev(), 1);
        assert_eq!(b.to_string(), "1 two 3");
    }
}
