//! What the view draws: the note in chunks of lines (one per top-level
//! block, see [`Syntax::chunk_starts`](super::Syntax::chunk_starts)), each line a list of segments
//! with a class, selection and carets. Plain text only: the view inserts
//! segments as text nodes.
//!
//! A chunk's id comes from its text, not its place, so typing in one
//! block leaves every other chunk equal to what was drawn before and the
//! view skips it. Positions inside a chunk are relative to it for the
//! same reason; [`Layout`] maps them back to the note.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};
use std::sync::Arc;

use super::Editor;
use super::buffer::Buffer;
use super::syntax::Run;
use crate::highlight::Class;

/// What a segment is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SegKind {
    /// Text of the note.
    Text,
    /// A caret, before the segment's (empty) text.
    Caret {
        /// The primary cursor's.
        primary: bool,
    },
    /// Text being composed by an input method: shown, not yet in the note.
    Preedit,
}

/// A piece of a line drawn one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seg {
    /// Byte offset of the text in its line.
    pub at: usize,
    /// The text, to insert as a text node (never as HTML).
    pub text: String,
    /// Its colour, if any.
    pub class: Option<Class>,
    /// Inside a selection.
    pub selected: bool,
    /// Under a block caret (Vim's Normal mode).
    pub block: bool,
    /// Text, a caret or preedit.
    pub kind: SegKind,
    /// Under a problem a language server reported (code files).
    pub mark: Option<Mark>,
}

/// How bad a problem under some text is: the view draws a wavy line in
/// its colour, and a mark in the gutter for the worst on a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    /// An error.
    Error,
    /// A warning.
    Warning,
    /// Information.
    Info,
    /// A hint.
    Hint,
}

impl Mark {
    /// Its CSS class.
    pub fn css(self) -> &'static str {
        match self {
            Mark::Error => "error",
            Mark::Warning => "warning",
            Mark::Info => "info",
            Mark::Hint => "hint",
        }
    }
}

/// One line of the note, without its line break.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    /// Its segments, in order.
    pub segs: Vec<Seg>,
    /// The line break after the line is selected.
    pub eol_selected: bool,
    /// The worst problem on the line, for the gutter.
    pub mark: Option<Mark>,
}

/// Lines drawn together: a top-level block, or part of a long one.
#[derive(Debug, Clone)]
pub struct Chunk {
    /// Stable while the chunk's text (and, for code, its colours) is
    /// unchanged: a key for the view.
    pub id: u64,
    /// Its first line in the text.
    pub first: usize,
    /// How many lines it has.
    pub len: usize,
    /// Its lines; shared with the cache while no cursor is in it. Empty
    /// for a chunk outside [`Options::window`]: the view keeps its room.
    pub lines: Arc<Vec<Line>>,
}

impl Chunk {
    /// It is outside the window, drawn as empty room.
    pub fn is_placeholder(&self) -> bool {
        self.lines.is_empty() && self.len > 0
    }
}

impl PartialEq for Chunk {
    fn eq(&self, other: &Chunk) -> bool {
        self.id == other.id
            && self.first == other.first
            && self.len == other.len
            && (Arc::ptr_eq(&self.lines, &other.lines) || self.lines == other.lines)
    }
}

/// How carets look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaretStyle {
    /// A thin bar between characters.
    #[default]
    Bar,
    /// The character under the caret highlighted (Vim Normal mode).
    Block,
}

/// How to draw.
#[derive(Debug, Clone, Default)]
pub struct Options<'a> {
    /// How carets look.
    pub caret: CaretStyle,
    /// Text an input method is composing, at the primary caret.
    pub preedit: Option<&'a str>,
    /// Only chunks reaching into these lines are drawn; the others are
    /// placeholders of the same height. `None` draws every chunk.
    pub window: Option<std::ops::Range<usize>>,
}

/// Where each chunk starts, by id, to turn a position the view reports
/// back into a byte offset.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    first_line: HashMap<u64, usize>,
}

impl Layout {
    /// The byte offset of UTF-16 unit `units` after byte `at` of line
    /// `line` of chunk `chunk`.
    pub fn offset(
        &self,
        buf: &Buffer,
        chunk: u64,
        line: usize,
        at: usize,
        units: usize,
    ) -> Option<usize> {
        let line = self.first_line.get(&chunk)? + line;
        if line >= buf.line_count() {
            return Some(buf.len());
        }
        let (start, end) = (buf.line_start(line), buf.line_end(line));
        // The page's numbers may be stale: stay on this line, on a
        // character.
        let at = buf.floor(start + at.min(end - start));
        let rest = buf.slice(at, end);
        Some(buf.clamp(at + crate::utf16_to_byte(&rest, units)))
    }
}

/// Chunks drawn last time, without cursors, by id: unchanged chunks cost
/// nothing to draw again.
#[derive(Debug, Default)]
pub struct Cache {
    plain: HashMap<u64, Arc<Vec<Line>>>,
}

/// The note in chunks, ready to draw, and where each chunk starts. Chunks
/// whose text and cursors are unchanged come from `cache` and compare
/// equal to last time's, so a view can skip them.
#[must_use]
pub fn chunks(editor: &Editor, opts: &Options<'_>, cache: &mut Cache) -> (Vec<Chunk>, Layout) {
    let buf = editor.buffer();
    let syntax = editor.syntax();
    let starts = syntax.chunk_starts(buf);
    let mut seen: HashMap<u64, u64> = HashMap::new();
    let mut out = Vec::with_capacity(starts.len());
    let mut layout = Layout::default();
    let mut plain = HashMap::with_capacity(starts.len());
    for (i, &first) in starts.iter().enumerate() {
        let end_line = starts.get(i + 1).copied().unwrap_or(buf.line_count());
        let (from, to) = (buf.line_start(first), buf.line_start(end_line));
        let mut h = DefaultHasher::new();
        // Bytes, not `str`s: ids must not depend on the rope's chunking.
        for piece in buf.rope().byte_slice(from..to).chunks() {
            h.write(piece.as_bytes());
        }
        let shown = opts
            .window
            .as_ref()
            .is_none_or(|w| first < w.end && end_line > w.start);
        // Code colours a chunk from the whole file: its colours are part
        // of what makes it equal to last time's.
        let runs = (shown && !syntax.local()).then(|| syntax.runs(buf, from, to));
        if let Some(runs) = &runs {
            for r in runs {
                h.write_usize(r.from - from);
                h.write_usize(r.to - from);
                h.write(r.class.css().as_bytes());
            }
        }
        if !shown {
            h.write_u8(0xff);
        }
        let base = h.finish();
        let n = seen.entry(base).or_insert(0);
        let id = base.wrapping_add(n.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        *n += 1;
        layout.first_line.insert(id, first);
        let len = end_line - first;
        if !shown {
            out.push(Chunk {
                id,
                first,
                len,
                lines: Arc::new(Vec::new()),
            });
            continue;
        }
        let lines = match cache.plain.get(&id) {
            Some(l) => l.clone(),
            None => {
                let runs = runs.unwrap_or_else(|| syntax.runs(buf, from, to));
                Arc::new(plain_lines(buf, runs, first, end_line))
            }
        };
        plain.insert(id, lines.clone());
        let lines = decorate(editor, first, end_line, &lines, opts).map_or(lines, Arc::new);
        out.push(Chunk {
            id,
            first,
            len,
            lines,
        });
    }
    cache.plain = plain;
    (out, layout)
}

/// The lines cached for chunk `id`, if it was drawn last time.
#[cfg(test)]
pub(crate) fn cached(cache: &Cache, id: u64) -> Option<Arc<Vec<Line>>> {
    cache.plain.get(&id).cloned()
}

/// Lines `first..end` split at class changes.
fn plain_lines(buf: &Buffer, runs: Vec<Run>, first: usize, end: usize) -> Vec<Line> {
    let mut runs = runs.into_iter().peekable();
    let mut lines = Vec::with_capacity(end - first);
    for line in first..end {
        let (start, stop) = (buf.line_start(line), buf.line_end(line));
        let text = buf.line_text(line);
        let mut segs = Vec::new();
        let mut at = start;
        while at < stop {
            while runs.next_if(|r: &Run| r.to <= at).is_some() {}
            let (class, next) = match runs.peek() {
                Some(r) if r.from <= at => (Some(r.class), r.to.min(stop)),
                Some(r) => (None, r.from.min(stop)),
                None => (None, stop),
            };
            segs.push(Seg {
                at: at - start,
                text: text[at - start..next - start].to_owned(),
                class,
                selected: false,
                block: false,
                kind: SegKind::Text,
                mark: None,
            });
            at = next;
        }
        lines.push(Line {
            segs,
            eol_selected: false,
            mark: None,
        });
    }
    lines
}

/// The plain lines with selections, carets and preedit text, if any of
/// them falls in `first..end`; `None` when the chunk has none.
fn decorate(
    editor: &Editor,
    first: usize,
    end: usize,
    plain: &[Line],
    opts: &Options<'_>,
) -> Option<Vec<Line>> {
    let buf = editor.buffer();
    let (from, to) = (buf.line_start(first), buf.line_start(end));
    let sels = editor.selections();
    let touches = |s: &super::Selection| {
        (s.to() >= from && s.from() < to) || (end == buf.line_count() && s.head == buf.len())
    };
    if !sels.as_slice().iter().any(touches) {
        return None;
    }
    let mut lines = plain.to_vec();
    for (k, line) in lines.iter_mut().enumerate() {
        decorate_line(editor, first + k, line, opts);
    }
    Some(lines)
}

/// What the cursors do to one line: selected ranges and carets, as
/// offsets in the line.
#[derive(Default)]
struct LineMarks {
    /// Where segments must be cut.
    cuts: Vec<usize>,
    selected: Vec<(usize, usize)>,
    /// Caret offsets, and whether each is the primary.
    carets: Vec<(usize, bool)>,
    eol_selected: bool,
}

fn line_marks(editor: &Editor, n: usize, opts: &Options<'_>) -> LineMarks {
    let buf = editor.buffer();
    let sels = editor.selections();
    let primary = sels.primary();
    let (start, stop) = (buf.line_start(n), buf.line_end(n));
    let next_start = buf.line_start(n + 1);
    let mut m = LineMarks::default();
    for s in sels.as_slice() {
        if !s.is_empty() {
            let (a, b) = (s.from().max(start), s.to().min(stop));
            if a < b {
                m.selected.push((a - start, b - start));
                m.cuts.extend([a - start, b - start]);
            }
            if s.from() <= stop && s.to() > stop && next_start > stop {
                m.eol_selected = true;
            }
        }
        if s.head >= start && s.head <= stop {
            m.carets.push((s.head - start, *s == primary));
            m.cuts.push(s.head - start);
            if opts.caret == CaretStyle::Block {
                let next = buf.next_grapheme(s.head).min(stop).max(s.head) - start;
                m.cuts.push(next);
            }
        }
    }
    m
}

/// Line `n` (drawn as `line`) with its selections and carets.
fn decorate_line(editor: &Editor, n: usize, line: &mut Line, opts: &Options<'_>) {
    let LineMarks {
        cuts,
        selected,
        mut carets,
        eol_selected,
    } = line_marks(editor, n, opts);
    line.eol_selected |= eol_selected;
    if cuts.is_empty() && !line.eol_selected {
        return;
    }
    let mut segs = split_at(&line.segs, &cuts);
    for seg in &mut segs {
        let (a, b) = (seg.at, seg.at + seg.text.len());
        seg.selected = selected.iter().any(|&(f, t)| f <= a && b <= t && a < b);
        if opts.caret == CaretStyle::Block {
            seg.block = carets.iter().any(|&(c, _)| c == a) && a < b;
        }
    }
    // Carets go in as empty segments, before the text at their place.
    carets.sort_unstable();
    carets.dedup();
    for (c, is_primary) in carets.into_iter().rev() {
        let i = segs.iter().position(|s| s.at >= c).unwrap_or(segs.len());
        if opts.caret == CaretStyle::Bar || i == segs.len() {
            segs.insert(i, caret_seg(c, is_primary));
        } else if is_primary {
            segs.insert(i, caret_seg(c, true));
        }
        if is_primary && let Some(p) = opts.preedit.filter(|p| !p.is_empty()) {
            segs.insert(
                i + 1,
                Seg {
                    at: c,
                    text: p.to_owned(),
                    class: None,
                    selected: false,
                    block: false,
                    kind: SegKind::Preedit,
                    mark: None,
                },
            );
        }
    }
    line.segs = segs;
}

fn caret_seg(at: usize, primary: bool) -> Seg {
    Seg {
        at,
        text: String::new(),
        class: None,
        selected: false,
        block: false,
        kind: SegKind::Caret { primary },
        mark: None,
    }
}

/// Mark the text under `problems` (byte ranges of the text, sorted by
/// start) in the drawn chunks: their segments are cut at the problems'
/// edges, and each line gets its worst problem. A problem with no width
/// marks the character after it (or before it, at a line's end).
pub fn mark_problems(chunks: &mut [Chunk], buf: &Buffer, problems: &[(usize, usize, Mark)]) {
    if problems.is_empty() {
        return;
    }
    for chunk in chunks.iter_mut().filter(|c| !c.is_placeholder()) {
        let (from, to) = (
            buf.line_start(chunk.first),
            buf.line_start((chunk.first + chunk.len).min(buf.line_count())),
        );
        let to = if chunk.first + chunk.len >= buf.line_count() {
            buf.len()
        } else {
            to
        };
        let inside: Vec<(usize, usize, Mark)> = problems
            .iter()
            .filter(|&&(a, b, _)| a <= to && b >= from)
            .copied()
            .collect();
        if inside.is_empty() {
            continue;
        }
        let mut lines = (*chunk.lines).clone();
        for (i, line) in lines.iter_mut().enumerate() {
            let n = chunk.first + i;
            let (ls, le) = (buf.line_start(n), buf.line_end(n));
            let mut cuts = Vec::new();
            let mut spans = Vec::new();
            for &(a, b, m) in &inside {
                let (mut a, mut b) = (a.max(ls), b.min(le));
                if a > le || b < ls || (a == b && (a > le || a < ls)) {
                    continue;
                }
                if a == b {
                    // No width: the character after, or the one before.
                    if b < le {
                        b = buf.next_grapheme(b).min(le);
                    } else if a > ls {
                        a = buf.prev_grapheme(a);
                    }
                }
                line.mark = Some(line.mark.map_or(m, |old| old.min(m)));
                if a < b {
                    cuts.extend([a - ls, b - ls]);
                    spans.push((a - ls, b - ls, m));
                }
            }
            if spans.is_empty() {
                continue;
            }
            let mut segs = split_at(&line.segs, &cuts);
            for seg in &mut segs {
                if seg.kind != SegKind::Text {
                    continue;
                }
                let (a, b) = (seg.at, seg.at + seg.text.len());
                seg.mark = spans
                    .iter()
                    .filter(|&&(f, t, _)| f <= a && b <= t && a < b)
                    .map(|&(_, _, m)| m)
                    .min();
            }
            line.segs = segs;
        }
        chunk.lines = Arc::new(lines);
    }
}

/// `segs` cut at line offsets `cuts`.
fn split_at(segs: &[Seg], cuts: &[usize]) -> Vec<Seg> {
    let mut out = Vec::with_capacity(segs.len() + cuts.len());
    for seg in segs {
        let end = seg.at + seg.text.len();
        let mut points: Vec<usize> = cuts
            .iter()
            .copied()
            .filter(|&c| c > seg.at && c < end && seg.text.is_char_boundary(c - seg.at))
            .collect();
        points.sort_unstable();
        points.dedup();
        let mut from = seg.at;
        for p in points.into_iter().chain([end]) {
            out.push(Seg {
                at: from,
                text: seg.text[from - seg.at..p - seg.at].to_owned(),
                ..seg.clone()
            });
            from = p;
        }
    }
    out
}

/// Each line's text, rebuilt from its segments (for tests).
#[cfg(test)]
pub(crate) fn line_texts(chunks: &[Chunk]) -> Vec<String> {
    chunks
        .iter()
        .flat_map(|c| c.lines.iter())
        .map(|l| {
            l.segs
                .iter()
                .filter(|s| s.kind == SegKind::Text)
                .map(|s| s.text.as_str())
                .collect()
        })
        .collect()
}
