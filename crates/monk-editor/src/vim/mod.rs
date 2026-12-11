//! Vim keys for the source editor, as a state machine over the text and
//! the caret (a byte offset). The UI sends each key; in Normal and Visual
//! mode the machine answers with a caret move or a [`Change`], in Insert
//! mode it lets the key through to the editor until Esc. [`drive`] runs
//! it on the editor engine, whose undo history it uses.
//!
//! Covered: counts; motions `h j k l w b e 0 ^ $ gg G`; operators `d c y`
//! with a motion or doubled (`dd cc yy`, linewise); `x X r p P J`;
//! `i a I A o O`; `v` and `V` with `d x y c`; `u` undo (Ctrl+R redo is the
//! host's); `.` repeat, also of a change that typed text (`cw` + text +
//! Esc, then `.`).

use crate::Change;
use crate::engine::{EditError, EditKind, Editor, Edits, Selection, Selections};

/// The Vim mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Keys are commands.
    #[default]
    Normal,
    /// Keys type text, until Esc.
    Insert,
    /// `anchor` is where the selection started; `line` for `V`.
    Visual {
        /// Where the selection started.
        anchor: usize,
        /// Whole lines (`V`) rather than characters (`v`).
        line: bool,
    },
}

/// A key the UI sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// A printable character.
    Char(char),
    /// Escape.
    Esc,
    /// Return.
    Enter,
    /// Backspace.
    Backspace,
}

/// What the UI should do with a key.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Insert mode: the text field handles the key itself.
    Pass,
    /// Put the caret at `caret`, after applying `change` if there is one.
    Do {
        /// The edit to apply first, if any.
        change: Option<Change>,
        /// Where the caret goes.
        caret: usize,
    },
    /// `u`: undo the last change (the host's undo history).
    Undo,
}

/// What [`drive`] did with a key.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "the edits keep the host's copy of the text in step"]
pub enum Driven {
    /// Insert mode: the key is the editor's; the host runs it as typing.
    Pass,
    /// Vim handled the key. The text changed by these edits (often none).
    Done(Edits),
}

/// Run `key` through `vim` on the editor engine: Vim's changes become
/// undoable edits, `u` is the editor's undo, and one Insert-mode session
/// (with the change that began it, as in `cw`) is one undo step. In Visual
/// mode the editor's selection shows Vim's. An error is a change Vim got
/// wrong; the text is then left as it was.
pub fn drive(vim: &mut Vim, ed: &mut Editor, key: Key, now_ms: u64) -> Result<Driven, EditError> {
    let text = ed.text();
    let caret = ed.selections().primary().head;
    let was_insert = vim.mode == Mode::Insert;
    let step = vim.key(&text, caret, key);
    let is_insert = vim.mode == Mode::Insert;
    let edits = match step {
        Step::Pass => return Ok(Driven::Pass),
        Step::Undo => ed.undo(),
        Step::Do { change, caret } => {
            if is_insert && !was_insert {
                ed.begin_group();
            }
            if was_insert && !is_insert {
                ed.end_group();
            }
            match change {
                Some(change) => ed.edit(vec![change], EditKind::Other, now_ms, |_, _| {
                    Selections::single(Selection::caret(caret))
                })?,
                None => {
                    ed.set_selections(vec![Selection::caret(caret)], 0);
                    Vec::new()
                }
            }
        }
    };
    if let Mode::Visual { anchor, line } = vim.mode {
        show_visual(ed, anchor, line);
    }
    Ok(Driven::Done(edits))
}

/// Select what Visual mode covers, the head staying on Vim's caret (the
/// view draws the character under it as the block caret).
fn show_visual(ed: &mut Editor, anchor: usize, line: bool) {
    let text = ed.text();
    let caret = ed.selections().primary().head;
    let (from, to) = selection(&text, anchor, caret, line);
    let far = if caret >= anchor { from } else { to };
    ed.set_selections(vec![Selection::new(far, caret)], 0);
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Register {
    text: String,
    linewise: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Insert {
    /// The text and caret when Insert mode began (after the command's own
    /// change), to find what was typed.
    text: String,
    /// The command that began it, for `.`.
    keys: Vec<Key>,
}

/// The Vim state of one editor.
#[derive(Debug, Clone, Default)]
pub struct Vim {
    /// The current mode.
    pub mode: Mode,
    /// Keys of the command being typed.
    pending: Vec<Key>,
    register: Register,
    /// The last change: its keys, and the text it typed in Insert mode.
    last: Option<(Vec<Key>, String)>,
    insert: Option<Insert>,
    /// Column `j`/`k` aim for.
    want_col: Option<usize>,
}

mod parse;
mod text;

use parse::{Cmd, Entry, Motion, Op, Parsed, Target, parse};
pub use text::selection;
use text::{
    clamp_normal, diff, first_non_blank, line_end, line_offset, line_start, lines_range, next_char,
    prev_char, typed, word_back, word_end, word_start,
};
#[cfg(test)]
mod tests;

impl Vim {
    /// A machine in Normal mode with nothing pending.
    pub fn new() -> Vim {
        Vim::default()
    }

    /// Handle `key` with the field holding `text` and the caret at `caret`.
    pub fn key(&mut self, text: &str, caret: usize, key: Key) -> Step {
        let caret = caret.min(text.len());
        match self.mode {
            Mode::Insert => {
                if key != Key::Esc {
                    return Step::Pass;
                }
                if let Some(ins) = self.insert.take() {
                    let typed = typed(&ins.text, text);
                    if ins.keys.is_empty() {
                        self.last = None;
                    } else {
                        self.last = Some((ins.keys, typed));
                    }
                }
                self.mode = Mode::Normal;
                let at = if caret > line_start(text, caret) {
                    prev_char(text, caret)
                } else {
                    caret
                };
                Step::Do {
                    change: None,
                    caret: at,
                }
            }
            Mode::Normal | Mode::Visual { .. } => {
                if key == Key::Esc {
                    self.pending.clear();
                    self.mode = Mode::Normal;
                    return still(caret);
                }
                self.pending.push(key);
                match parse(&self.pending, matches!(self.mode, Mode::Visual { .. })) {
                    Parsed::More => still(caret),
                    Parsed::Invalid => {
                        self.pending.clear();
                        still(caret)
                    }
                    Parsed::Done(cmd) => {
                        let keys = std::mem::take(&mut self.pending);
                        self.run(text, caret, cmd, keys)
                    }
                }
            }
        }
    }

    fn run(&mut self, text: &str, caret: usize, cmd: Cmd, keys: Vec<Key>) -> Step {
        if let Mode::Visual { anchor, line } = self.mode {
            return self.visual(text, caret, anchor, line, cmd, keys);
        }
        if !matches!(cmd, Cmd::Move(Motion::Down | Motion::Up, _)) {
            self.want_col = None;
        }
        match cmd {
            Cmd::Move(m, n) => {
                let to = self.motion(text, caret, m, n);
                still(clamp_normal(text, to))
            }
            Cmd::Undo => Step::Undo,
            Cmd::Repeat(n) => self.repeat(text, caret, n),
            Cmd::Visual(line) => {
                self.mode = Mode::Visual {
                    anchor: caret,
                    line,
                };
                still(caret)
            }
            Cmd::Enter(entry) => {
                let (change, at) = entry_change(text, caret, entry);
                self.begin_insert(text, change.as_ref(), keys);
                Step::Do { change, caret: at }
            }
            Cmd::Op(op, target, n) => {
                let (from, to, linewise) = match target {
                    Target::Lines => {
                        let (f, t) = lines_range(text, caret, n);
                        (f, t, true)
                    }
                    Target::Motion(m) => {
                        // `cw` changes to the end of the word, as in Vim.
                        let m = if op == Op::Change && m == Motion::WordStart {
                            Motion::WordEnd
                        } else {
                            m
                        };
                        let to = self.motion(text, caret, m, n);
                        if m.linewise() {
                            let (a, b) = (caret.min(to), caret.max(to));
                            let (f, _) = lines_range(text, a, 1);
                            let (_, t) = lines_range(text, b, 1);
                            (f, t, true)
                        } else {
                            let (a, mut b) = (caret.min(to), caret.max(to));
                            if m.inclusive() && b < text.len() && !text[b..].starts_with('\n') {
                                b = next_char(text, b);
                            }
                            // `dw` over the last word of a line stops at the
                            // line's end, as in Vim.
                            if m == Motion::WordStart
                                && let Some(nl) = text[a..b].rfind('\n')
                                && nl > 0
                                && text[a + nl..b].trim().is_empty()
                            {
                                b = a + nl;
                            }
                            (a, b, false)
                        }
                    }
                };
                self.operate(text, caret, op, from, to, linewise, keys)
            }
            Cmd::Delete(n, before) => {
                let (from, to) = if before {
                    let start = line_start(text, caret);
                    let mut f = caret;
                    for _ in 0..n {
                        if f > start {
                            f = prev_char(text, f);
                        }
                    }
                    (f, caret)
                } else {
                    let end = line_end(text, caret);
                    let mut t = caret;
                    for _ in 0..n {
                        if t < end {
                            t = next_char(text, t);
                        }
                    }
                    (caret, t)
                };
                if from == to {
                    return still(caret);
                }
                self.operate(text, caret, Op::Delete, from, to, false, keys)
            }
            Cmd::Replace(c, n) => {
                let end = line_end(text, caret);
                let mut to = caret;
                for _ in 0..n {
                    if to >= end {
                        return still(caret);
                    }
                    to = next_char(text, to);
                }
                let insert: String = std::iter::repeat_n(c, n).collect();
                let at = caret + insert.len() - c.len_utf8();
                self.change(Change::new(caret, to, insert), at, keys)
            }
            Cmd::Put(before, n) => {
                if self.register.text.is_empty() {
                    return still(caret);
                }
                let body = self.register.text.repeat(n);
                if self.register.linewise {
                    let at = if before {
                        line_start(text, caret)
                    } else {
                        let e = line_end(text, caret);
                        if e < text.len() { e + 1 } else { e }
                    };
                    let insert = if at == text.len() && !text.ends_with('\n') && !text.is_empty() {
                        format!("\n{}", body.trim_end_matches('\n'))
                    } else {
                        body
                    };
                    let caret_at = if at == text.len() && insert.starts_with('\n') {
                        at + 1
                    } else {
                        at
                    };
                    self.change(Change::new(at, at, insert), caret_at, keys)
                } else {
                    let at = if before || text.is_empty() || text[caret..].starts_with('\n') {
                        caret
                    } else {
                        next_char(text, caret)
                    };
                    let end = at + body.len();
                    let caret_at = prev_char(&format!("{}{body}", &text[..at]), end);
                    self.change(Change::new(at, at, body), caret_at, keys)
                }
            }
            Cmd::Join(n) => {
                let mut cur = text.to_owned();
                let mut at = caret;
                for _ in 0..n.max(1) {
                    let e = line_end(&cur, at);
                    if e >= cur.len() {
                        break;
                    }
                    let next_start = e + 1;
                    let rest = &cur[next_start..];
                    let skip = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                    cur.replace_range(e..next_start + skip, " ");
                    at = e;
                }
                if cur == text {
                    return still(caret);
                }
                let (from, to, ins) = diff(text, &cur);
                self.change(Change::new(from, to, ins), at, keys)
            }
        }
    }

    fn visual(
        &mut self,
        text: &str,
        caret: usize,
        anchor: usize,
        line: bool,
        cmd: Cmd,
        _keys: Vec<Key>,
    ) -> Step {
        let (a, b) = (anchor.min(caret), anchor.max(caret));
        let (from, to) = if line {
            (lines_range(text, a, 1).0, lines_range(text, b, 1).1)
        } else {
            (
                a,
                if b < text.len() {
                    next_char(text, b)
                } else {
                    b
                },
            )
        };
        let op = match cmd {
            Cmd::Move(m, n) => {
                let to = self.motion(text, caret, m, n);
                return still(clamp_normal(text, to));
            }
            Cmd::Delete(..) | Cmd::Op(Op::Delete, ..) => Op::Delete,
            Cmd::Op(Op::Yank, ..) => Op::Yank,
            Cmd::Op(Op::Change, ..) => Op::Change,
            Cmd::Visual(l) => {
                self.mode = if l == line {
                    Mode::Normal
                } else {
                    Mode::Visual { anchor, line: l }
                };
                return still(caret);
            }
            _ => return still(caret),
        };
        self.mode = Mode::Normal;
        // Visual changes are not repeated by `.`.
        self.operate(text, caret, op, from, to, line, Vec::new())
    }

    #[allow(clippy::too_many_arguments)]
    fn operate(
        &mut self,
        text: &str,
        caret: usize,
        op: Op,
        from: usize,
        to: usize,
        linewise: bool,
        keys: Vec<Key>,
    ) -> Step {
        if from == to && op != Op::Change {
            return still(caret);
        }
        self.register = Register {
            text: text[from..to].to_owned(),
            linewise,
        };
        if linewise && !self.register.text.ends_with('\n') {
            self.register.text.push('\n');
        }
        match op {
            Op::Yank => still(from.min(caret)),
            Op::Delete => {
                // Deleting the last line takes the line break before it.
                let (f, t) = if linewise
                    && to == text.len()
                    && from > 0
                    && !text[from..to].ends_with('\n')
                {
                    (from - 1, to)
                } else {
                    (from, to)
                };
                let after = format!("{}{}", &text[..f], &text[t..]);
                let at = if linewise {
                    first_non_blank(&after, line_start(&after, f.min(after.len())))
                } else {
                    clamp_normal(&after, f)
                };
                self.change(Change::new(f, t, ""), at, keys)
            }
            Op::Change => {
                // `cc` keeps the line itself.
                let (f, t) = if linewise {
                    let t = if text[from..to].ends_with('\n') {
                        to - 1
                    } else {
                        to
                    };
                    (from, t)
                } else {
                    (from, to)
                };
                let change = Change::new(f, t, "");
                let after = change.apply(text);
                self.mode = Mode::Insert;
                self.insert = Some(Insert { text: after, keys });
                Step::Do {
                    change: Some(change),
                    caret: f,
                }
            }
        }
    }

    fn change(&mut self, change: Change, at: usize, keys: Vec<Key>) -> Step {
        if !keys.is_empty() {
            self.last = Some((keys, String::new()));
        }
        Step::Do {
            change: Some(change),
            caret: at,
        }
    }

    fn begin_insert(&mut self, text: &str, change: Option<&Change>, keys: Vec<Key>) {
        let after = change.map_or_else(|| text.to_owned(), |c| c.apply(text));
        self.mode = Mode::Insert;
        self.insert = Some(Insert { text: after, keys });
    }

    /// `.`: the last change again, `n` times; one undo step.
    fn repeat(&mut self, text: &str, caret: usize, n: usize) -> Step {
        let Some((keys, typed)) = self.last.clone() else {
            return still(caret);
        };
        let mut cur = text.to_owned();
        let mut at = caret;
        for _ in 0..n.max(1) {
            for k in &keys {
                if let Step::Do { change, caret } = self.key(&cur, at, *k) {
                    if let Some(c) = change {
                        cur = c.apply(&cur);
                    }
                    at = caret;
                }
            }
            if self.mode == Mode::Insert {
                cur.insert_str(at, &typed);
                at += typed.len();
                if let Step::Do { caret, .. } = self.key(&cur, at, Key::Esc) {
                    at = caret;
                }
            }
        }
        self.last = Some((keys, typed));
        if cur == text {
            return still(at);
        }
        Step::Do {
            change: Some(crate::minimal_change(text, &cur)),
            caret: at,
        }
    }

    /// Where motion `m` leads, `n` times. For `gg` and `G`, `n` is the line
    /// number, 0 when none was typed.
    fn motion(&mut self, text: &str, caret: usize, m: Motion, n: usize) -> usize {
        let line_count = n;
        let n = n.max(1);
        let mut at = caret;
        match m {
            Motion::Left => {
                let start = line_start(text, caret);
                for _ in 0..n {
                    if at > start {
                        at = prev_char(text, at);
                    }
                }
            }
            Motion::Right => {
                let end = line_end(text, caret);
                for _ in 0..n {
                    if at < end {
                        at = next_char(text, at);
                    }
                }
            }
            Motion::Down | Motion::Up => {
                let col = *self
                    .want_col
                    .get_or_insert_with(|| text[line_start(text, caret)..caret].chars().count());
                for _ in 0..n {
                    at = if m == Motion::Down {
                        let e = line_end(text, at);
                        if e >= text.len() {
                            break;
                        }
                        e + 1
                    } else {
                        let s = line_start(text, at);
                        if s == 0 {
                            break;
                        }
                        line_start(text, s - 1)
                    };
                }
                let start = line_start(text, at);
                let end = line_end(text, at);
                at = text[start..end]
                    .char_indices()
                    .nth(col)
                    .map_or(end, |(i, _)| start + i);
                at = clamp_normal(text, at);
            }
            Motion::WordStart => {
                for _ in 0..n {
                    at = word_start(text, at);
                }
            }
            Motion::WordBack => {
                for _ in 0..n {
                    at = word_back(text, at);
                }
            }
            Motion::WordEnd => {
                for _ in 0..n {
                    at = word_end(text, at);
                }
            }
            Motion::LineStart => at = line_start(text, caret),
            Motion::FirstNonBlank => at = first_non_blank(text, line_start(text, caret)),
            Motion::LineEnd => {
                for _ in 1..n {
                    let e = line_end(text, at);
                    if e < text.len() {
                        at = e + 1;
                    }
                }
                at = line_end(text, at);
            }
            Motion::Top | Motion::Bottom => {
                let line = if line_count > 0 {
                    line_count
                } else if m == Motion::Top {
                    1
                } else {
                    text.lines().count().max(1)
                };
                at = line_offset(text, line);
                at = first_non_blank(text, at);
            }
        }
        at
    }
}

fn still(caret: usize) -> Step {
    Step::Do {
        change: None,
        caret,
    }
}

/// The change an Insert entry makes, and where typing starts.
fn entry_change(text: &str, caret: usize, entry: Entry) -> (Option<Change>, usize) {
    match entry {
        Entry::Before => (None, caret),
        Entry::After => {
            let end = line_end(text, caret);
            (
                None,
                if caret < end {
                    next_char(text, caret)
                } else {
                    caret
                },
            )
        }
        Entry::LineFirst => (None, first_non_blank(text, line_start(text, caret))),
        Entry::LineEnd => (None, line_end(text, caret)),
        Entry::Below => {
            let e = line_end(text, caret);
            (Some(Change::new(e, e, "\n")), e + 1)
        }
        Entry::Above => {
            let s = line_start(text, caret);
            (Some(Change::new(s, s, "\n")), s)
        }
    }
}
