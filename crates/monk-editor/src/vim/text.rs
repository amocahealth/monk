//! Text helpers for the Vim machine: lines, characters (graphemes) and
//! words over a `&str` and a byte offset.

use unicode_segmentation::GraphemeCursor;

/// What was typed: `now` is `before` with one run of text inserted.
pub(super) fn typed(before: &str, now: &str) -> String {
    diff(before, now).2
}

/// The smallest `from..to` of `a` that, replaced by the returned text,
/// gives `b`.
pub(super) fn diff(a: &str, b: &str) -> (usize, usize, String) {
    let prefix = a
        .char_indices()
        .zip(b.chars())
        .find(|((_, x), y)| x != y)
        .map_or(a.len().min(b.len()), |((i, _), _)| i);
    let max_suffix = (a.len() - prefix).min(b.len() - prefix);
    let suffix = a[prefix..]
        .chars()
        .rev()
        .zip(b[prefix..].chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .scan(0, |acc, l| {
            *acc += l;
            Some(*acc)
        })
        .take_while(|s| *s <= max_suffix)
        .last()
        .unwrap_or(0);
    (
        prefix,
        a.len() - suffix,
        b[prefix..b.len() - suffix].to_owned(),
    )
}

pub(super) fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// The offset of the line break ending the line (or the text's end).
pub(super) fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i)
}

/// Line `n` (from 1), clamped to the last.
pub(super) fn line_offset(text: &str, n: usize) -> usize {
    let mut at = 0;
    for _ in 1..n.max(1) {
        let e = line_end(text, at);
        if e >= text.len() {
            break;
        }
        at = e + 1;
    }
    at
}

pub(super) fn first_non_blank(text: &str, start: usize) -> usize {
    let end = line_end(text, start);
    text[start..end]
        .char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map_or(start, |(i, _)| start + i)
}

/// `n` lines from the caret's line, with the last line break.
pub(super) fn lines_range(text: &str, caret: usize, n: usize) -> (usize, usize) {
    let from = line_start(text, caret);
    let mut to = from;
    for _ in 0..n.max(1) {
        let e = line_end(text, to);
        to = if e < text.len() { e + 1 } else { e };
        if e >= text.len() {
            break;
        }
    }
    (from, to)
}

/// The boundary after the grapheme at `at` (an accent or a skin tone
/// moves with its letter, as in the editor).
pub(super) fn next_char(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .next_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(at)
}

/// The boundary before the grapheme that ends at `at`.
pub(super) fn prev_char(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .prev_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(at)
}

/// In Normal mode the caret sits on a character, not after the last one.
pub(super) fn clamp_normal(text: &str, at: usize) -> usize {
    let at = at.min(text.len());
    let end = line_end(text, at);
    if at == end && at > line_start(text, at) {
        prev_char(text, at)
    } else {
        at
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum Class {
    Space,
    Word,
    Punct,
}

pub(super) fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

pub(super) fn char_at(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

pub(super) fn word_start(text: &str, at: usize) -> usize {
    let Some(c) = char_at(text, at) else {
        return at;
    };
    let mut i = at;
    let k = class(c);
    if k != Class::Space {
        while let Some(c) = char_at(text, i) {
            if class(c) != k {
                break;
            }
            i = next_char(text, i);
        }
    }
    // An empty line is a word.
    while let Some(c) = char_at(text, i) {
        if class(c) != Class::Space {
            break;
        }
        if c == '\n' && char_at(text, next_char(text, i)) == Some('\n') {
            return next_char(text, i);
        }
        i = next_char(text, i);
    }
    i.min(text.len())
}

pub(super) fn word_back(text: &str, at: usize) -> usize {
    let mut i = at;
    while i > 0 {
        let p = prev_char(text, i);
        if class(char_at(text, p).unwrap_or(' ')) != Class::Space {
            break;
        }
        i = p;
    }
    if i == 0 {
        return 0;
    }
    let k = class(char_at(text, prev_char(text, i)).unwrap_or(' '));
    while i > 0 {
        let p = prev_char(text, i);
        if class(char_at(text, p).unwrap_or(' ')) != k {
            break;
        }
        i = p;
    }
    i
}

pub(super) fn word_end(text: &str, at: usize) -> usize {
    let mut i = next_char(text, at);
    while let Some(c) = char_at(text, i) {
        if class(c) != Class::Space {
            break;
        }
        i = next_char(text, i);
    }
    let Some(c) = char_at(text, i) else {
        return prev_char(text, text.len()).max(at);
    };
    let k = class(c);
    loop {
        let n = next_char(text, i);
        match char_at(text, n) {
            Some(c) if class(c) == k => i = n,
            _ => return i,
        }
    }
}

/// What Visual mode shows selected, as a byte range: `anchor` to `caret`
/// with the caret's character, or whole lines for `V`.
pub fn selection(text: &str, anchor: usize, caret: usize, line: bool) -> (usize, usize) {
    let (a, b) = (
        anchor.min(caret).min(text.len()),
        anchor.max(caret).min(text.len()),
    );
    if line {
        let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
        let end = text[b..].find('\n').map_or(text.len(), |i| b + i);
        (start, end)
    } else {
        let end = text[b..].chars().next().map_or(b, |c| b + c.len_utf8());
        (a, end)
    }
}
