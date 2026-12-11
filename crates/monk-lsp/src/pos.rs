//! Positions: the editor counts bytes, the protocol counts lines and
//! characters, in UTF-8 bytes or UTF-16 units as the server and Monk agreed
//! at start (`positionEncoding`). Lines break at `\n` only, as in the
//! editor.

use lsp_types::{Position, PositionEncodingKind, Range, TextDocumentContentChangeEvent};

/// How a position's `character` counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    /// UTF-8 bytes: the editor's own offsets.
    Utf8,
    /// UTF-16 code units: the protocol's default.
    #[default]
    Utf16,
}

impl Encoding {
    /// The encoding a server chose (`None`: it did not say, so UTF-16).
    pub fn from_kind(kind: Option<&PositionEncodingKind>) -> Encoding {
        match kind {
            Some(k) if *k == PositionEncodingKind::UTF8 => Encoding::Utf8,
            _ => Encoding::Utf16,
        }
    }

    /// Its name in the protocol.
    pub fn kind(self) -> PositionEncodingKind {
        match self {
            Encoding::Utf8 => PositionEncodingKind::UTF8,
            Encoding::Utf16 => PositionEncodingKind::UTF16,
        }
    }
}

/// Where each line of a text starts, to turn offsets into positions and
/// back without walking the text each time.
#[derive(Debug, Clone)]
pub struct LineIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
    enc: Encoding,
}

impl<'a> LineIndex<'a> {
    /// The lines of `text`.
    pub fn new(text: &'a str, enc: Encoding) -> LineIndex<'a> {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        LineIndex { text, starts, enc }
    }

    /// The position of byte `at` (moved back onto a character, and to the
    /// end of the text at most).
    pub fn position(&self, at: usize) -> Position {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        let line = self.starts.partition_point(|&s| s <= at) - 1;
        let start = self.starts[line];
        let character = match self.enc {
            Encoding::Utf8 => at - start,
            Encoding::Utf16 => self.text[start..at].encode_utf16().count(),
        };
        Position::new(line as u32, character as u32)
    }

    /// The byte offset of `pos`. A line past the end is the end of the
    /// text; a character past the end of its line is the line's end; one
    /// inside a character (half a surrogate pair) is that character's
    /// start.
    pub fn offset(&self, pos: Position) -> usize {
        let line = pos.line as usize;
        let Some(&start) = self.starts.get(line) else {
            return self.text.len();
        };
        let end = self
            .starts
            .get(line + 1)
            .map_or(self.text.len(), |&next| next - 1);
        let line_text = &self.text[start..end];
        let want = pos.character as usize;
        match self.enc {
            Encoding::Utf8 => {
                let mut at = want.min(line_text.len());
                while !line_text.is_char_boundary(at) {
                    at -= 1;
                }
                start + at
            }
            Encoding::Utf16 => {
                let mut units = 0;
                for (i, c) in line_text.char_indices() {
                    if units + c.len_utf16() > want {
                        return start + i;
                    }
                    units += c.len_utf16();
                }
                end
            }
        }
    }

    /// The range of bytes `from..to`.
    pub fn range(&self, from: usize, to: usize) -> Range {
        Range::new(self.position(from), self.position(to))
    }

    /// The bytes of `range`, in order.
    pub fn bytes(&self, range: Range) -> (usize, usize) {
        let (a, b) = (self.offset(range.start), self.offset(range.end));
        (a.min(b), a.max(b))
    }
}

/// One replacement in byte offsets: bytes `from..to` of the text before
/// become `insert`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Splice {
    /// Where it starts.
    pub from: usize,
    /// Where it ends.
    pub to: usize,
    /// The new text.
    pub insert: String,
}

/// The `didChange` events for `splices` (sorted, apart, all against
/// `before`), in the order the server applies them: last first, so each
/// one's positions are still those of the text before.
pub fn content_changes(
    before: &str,
    splices: &[Splice],
    enc: Encoding,
) -> Vec<TextDocumentContentChangeEvent> {
    let index = LineIndex::new(before, enc);
    splices
        .iter()
        .rev()
        .map(|s| TextDocumentContentChangeEvent {
            range: Some(index.range(s.from, s.to)),
            range_length: None,
            text: s.insert.clone(),
        })
        .collect()
}

/// `text` with `changes` applied in order, as a server does (a change
/// without a range replaces the whole text).
pub fn apply_changes(
    text: &str,
    changes: &[TextDocumentContentChangeEvent],
    enc: Encoding,
) -> String {
    let mut out = text.to_owned();
    for c in changes {
        match c.range {
            None => out = c.text.clone(),
            Some(r) => {
                let (a, b) = LineIndex::new(&out, enc).bytes(r);
                out.replace_range(a..b, &c.text);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_utf16_units_or_bytes() {
        let text = "ab\nxé😀z\n";
        let u16 = LineIndex::new(text, Encoding::Utf16);
        let z = text.find('z').unwrap();
        assert_eq!(u16.position(z), Position::new(1, 4), "é is 1 unit, 😀 is 2");
        assert_eq!(u16.offset(Position::new(1, 4)), z);
        let u8 = LineIndex::new(text, Encoding::Utf8);
        assert_eq!(u8.position(z), Position::new(1, 7));
        assert_eq!(u8.offset(Position::new(1, 7)), z);
        // Out of range: clamped.
        assert_eq!(u16.offset(Position::new(0, 99)), 2, "the line's end");
        assert_eq!(u16.offset(Position::new(9, 0)), text.len());
        let emoji = text.find('😀').unwrap();
        assert_eq!(
            u16.offset(Position::new(1, 3)),
            emoji,
            "half a surrogate pair"
        );
        assert_eq!(u8.position(emoji + 1), u8.position(emoji), "inside a char");
        assert_eq!(u16.position(text.len()), Position::new(2, 0));
    }

    #[test]
    fn changes_apply_last_first_like_a_server() {
        let before = "fn a() {}\nlet é = 1;\n";
        let splices = vec![
            Splice {
                from: 3,
                to: 4,
                insert: "main".into(),
            },
            Splice {
                from: before.find('1').unwrap(),
                to: before.find('1').unwrap() + 1,
                insert: "2\nlet b = 3".into(),
            },
        ];
        for enc in [Encoding::Utf8, Encoding::Utf16] {
            let changes = content_changes(before, &splices, enc);
            assert_eq!(
                apply_changes(before, &changes, enc),
                "fn main() {}\nlet é = 2\nlet b = 3;\n"
            );
        }
    }
}
