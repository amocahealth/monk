//! Caret motions over a [`Buffer`]. Up and Down here are by text line;
//! the view moves by screen row in wrapped text itself and reports where
//! the caret landed.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::buffer::Buffer;
use super::selection::Selection;

/// Where a caret can move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// One grapheme back (over a line break to the line before).
    Left,
    /// One grapheme on.
    Right,
    /// To the start of the word before.
    WordLeft,
    /// To the end of the word after.
    WordRight,
    /// One line up, aiming at the goal column.
    Up,
    /// One line down, aiming at the goal column.
    Down,
    /// The first non-blank, or the line's start when already there.
    LineStart,
    /// The line's end, before its line break.
    LineEnd,
    /// The note's start.
    DocStart,
    /// The note's end.
    DocEnd,
    /// This many lines up.
    PageUp(usize),
    /// This many lines down.
    PageDown(usize),
    /// The blank line before, or the start.
    ParagraphUp,
    /// The blank line after, or the end.
    ParagraphDown,
}

/// What word motions see a character as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CharClass {
    Space,
    Word,
    Punct,
}

pub(crate) fn class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

/// `sel` moved by `m`; `extend` keeps its anchor.
#[must_use]
pub(crate) fn move_sel(buf: &Buffer, sel: Selection, m: Motion, extend: bool) -> Selection {
    if !extend && !sel.is_empty() {
        match m {
            Motion::Left => return Selection::caret(sel.from()),
            Motion::Right => return Selection::caret(sel.to()),
            _ => {}
        }
    }
    let (head, goal) = match m {
        Motion::Up => vertical(buf, sel, -1),
        Motion::Down => vertical(buf, sel, 1),
        Motion::PageUp(n) => vertical(buf, sel, -(n.max(1) as isize)),
        Motion::PageDown(n) => vertical(buf, sel, n.max(1) as isize),
        other => (target(buf, sel.head, other), None),
    };
    let anchor = if extend { sel.anchor } else { head };
    Selection { anchor, head, goal }
}

fn target(buf: &Buffer, at: usize, m: Motion) -> usize {
    match m {
        Motion::Left => buf.prev_grapheme(at),
        Motion::Right => buf.next_grapheme(at),
        Motion::WordLeft => word_left(buf, at),
        Motion::WordRight => word_right(buf, at),
        Motion::LineStart => {
            let line = buf.line_of(at);
            let start = buf.line_start(line);
            let text = buf.line_text(line);
            let first = start + (text.len() - text.trim_start().len());
            if at == first { start } else { first }
        }
        Motion::LineEnd => buf.line_end(buf.line_of(at)),
        Motion::DocStart => 0,
        Motion::DocEnd => buf.len(),
        Motion::ParagraphUp => paragraph(buf, at, false),
        Motion::ParagraphDown => paragraph(buf, at, true),
        Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_) => at,
    }
}

/// Column of `at` on its line, in graphemes (what the eye counts).
pub(crate) fn column(buf: &Buffer, at: usize) -> usize {
    let line = buf.line_of(at);
    buf.slice(buf.line_start(line), at).graphemes(true).count()
}

/// The position at column `col` (in graphemes) of `line`, or its end.
pub(crate) fn at_column(buf: &Buffer, line: usize, col: usize) -> usize {
    let start = buf.line_start(line);
    let text = buf.line_text(line);
    start
        + text
            .grapheme_indices(true)
            .nth(col)
            .map_or(text.len(), |(i, _)| i)
}

fn vertical(buf: &Buffer, sel: Selection, lines: isize) -> (usize, Option<usize>) {
    let goal = sel.goal.unwrap_or_else(|| column(buf, sel.head));
    let line = buf.line_of(sel.head);
    let last = buf.line_count().saturating_sub(1);
    let target = line as isize + lines;
    if target < 0 {
        return (0, Some(goal));
    }
    if target as usize > last {
        return (buf.len(), Some(goal));
    }
    (at_column(buf, target as usize, goal), Some(goal))
}

fn word_right(buf: &Buffer, at: usize) -> usize {
    let line_end = buf.line_end(buf.line_of(at));
    if at >= line_end {
        return buf.next_grapheme(at);
    }
    let mut p = at;
    while p < line_end && buf.char_at(p).is_some_and(|c| class(c) == CharClass::Space) {
        p = buf.next_grapheme(p);
    }
    let Some(first) = buf.char_at(p).filter(|_| p < line_end) else {
        return p;
    };
    let k = class(first);
    while p < line_end && buf.char_at(p).is_some_and(|c| class(c) == k) {
        p = buf.next_grapheme(p);
    }
    p
}

fn word_left(buf: &Buffer, at: usize) -> usize {
    let line_start = buf.line_start(buf.line_of(at));
    if at <= line_start {
        return buf.prev_grapheme(at);
    }
    let mut p = at;
    while p > line_start
        && buf
            .char_before(p)
            .is_some_and(|c| class(c) == CharClass::Space)
    {
        p = buf.prev_grapheme(p);
    }
    let Some(last) = buf.char_before(p).filter(|_| p > line_start) else {
        return p;
    };
    let k = class(last);
    while p > line_start && buf.char_before(p).is_some_and(|c| class(c) == k) {
        p = buf.prev_grapheme(p);
    }
    p
}

/// The word (letters, digits, `_`) at or just before `at`, if any.
pub(crate) fn word_at(buf: &Buffer, at: usize) -> Option<Range<usize>> {
    let is_word = |c: Option<char>| c.is_some_and(|c| class(c) == CharClass::Word);
    if !is_word(buf.char_at(at)) && !is_word(buf.char_before(at)) {
        return None;
    }
    let (mut from, mut to) = (at, at);
    while is_word(buf.char_before(from)) {
        from = buf.prev_grapheme(from);
    }
    while is_word(buf.char_at(to)) {
        to = buf.next_grapheme(to);
    }
    (from < to).then_some(from..to)
}

/// The next (or previous) blank line, or the end (start) of the note.
fn paragraph(buf: &Buffer, at: usize, down: bool) -> usize {
    let mut line = buf.line_of(at) as isize;
    let last = buf.line_count() as isize - 1;
    let blank = |l: isize| buf.line_text(l as usize).trim().is_empty();
    let step = if down { 1 } else { -1 };
    // Leave the blank lines we are on, then find the next one.
    while (0..=last).contains(&(line + step)) && blank(line) {
        line += step;
    }
    while (0..=last).contains(&(line + step)) {
        line += step;
        if blank(line) {
            return buf.line_start(line as usize);
        }
    }
    if down { buf.len() } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(text: &str, at: usize, m: Motion) -> usize {
        move_sel(&Buffer::new(text), Selection::caret(at), m, false).head
    }

    #[test]
    fn word_motions_stop_at_class_changes_and_line_ends() {
        let t = "foo.bar  baz\nnext";
        assert_eq!(mv(t, 0, Motion::WordRight), 3);
        assert_eq!(mv(t, 3, Motion::WordRight), 4);
        assert_eq!(mv(t, 7, Motion::WordRight), 12);
        assert_eq!(mv(t, 12, Motion::WordRight), 13, "over the line break");
        assert_eq!(mv(t, 12, Motion::WordLeft), 9);
        assert_eq!(mv(t, 13, Motion::WordLeft), 12);
    }

    #[test]
    fn up_and_down_keep_the_goal_column() {
        let buf = Buffer::new("long line\nab\nlong line");
        let s = move_sel(&buf, Selection::caret(7), Motion::Down, false);
        assert_eq!(s.head, 12, "end of the short line");
        let s = move_sel(&buf, s, Motion::Down, false);
        assert_eq!(s.head, 20, "column 7 again");
        let s = move_sel(&buf, Selection::caret(3), Motion::Up, false);
        assert_eq!(s.head, 0, "past the top: the start");
    }

    #[test]
    fn home_toggles_between_indent_and_line_start() {
        let t = "  - item";
        assert_eq!(mv(t, 6, Motion::LineStart), 2);
        assert_eq!(mv(t, 2, Motion::LineStart), 0);
        assert_eq!(mv(t, 0, Motion::LineEnd), 8);
    }

    #[test]
    fn a_selection_collapses_to_its_side() {
        let buf = Buffer::new("abcdef");
        let s = Selection::new(4, 1);
        assert_eq!(move_sel(&buf, s, Motion::Left, false).head, 1);
        assert_eq!(move_sel(&buf, s, Motion::Right, false).head, 4);
        let e = move_sel(&buf, s, Motion::Left, true);
        assert_eq!((e.anchor, e.head), (4, 0));
    }

    #[test]
    fn words_and_paragraphs() {
        let buf = Buffer::new("one two\n\nthree");
        assert_eq!(word_at(&buf, 5), Some(4..7));
        assert_eq!(word_at(&buf, 7), Some(4..7), "just after a word");
        assert_eq!(word_at(&buf, 8), None);
        assert_eq!(mv("one two\n\nthree", 0, Motion::ParagraphDown), 8);
        assert_eq!(mv("one two\n\nthree", 10, Motion::ParagraphUp), 8);
    }
}
