//! The editor engine ([ADR 0023](../../../../docs/adr/0023-rust-editor-engine.md)):
//! a note's text as a rope, any number of cursors, undo and redo, and
//! Markdown syntax kept up to date as the text changes. No GUI: the
//! desktop app sends [`Command`]s and draws [`display`] lines.
//!
//! Every edit returns the [`ChangeSet`]s it made, in order, so the app can
//! keep its own copy of the text (the one it saves) in step.

pub mod buffer;
pub mod change;
pub mod display;
mod error;
mod history;
pub mod input;
pub mod motion;
pub mod selection;
pub mod syntax;

pub use buffer::Buffer;
pub use change::{Assoc, ChangeSet};
pub use error::EditError;
pub use history::EditKind;
pub use motion::Motion;
pub use selection::{Selection, Selections};
pub use syntax::Syntax;

use unicode_segmentation::UnicodeSegmentation;

use crate::Change;

/// What the editor can be told to do; keys and menus map onto these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Typed or pasted text, replacing each selection. With as many lines
    /// as cursors, each cursor gets one line.
    Insert(String),
    /// Typing in the hidden textarea, rewritten ([`input::Effect::Edit`],
    /// autocorrect): delete `delete` characters before each cursor, then
    /// insert `insert`.
    ReplaceBefore {
        /// Characters to delete before each cursor.
        delete: usize,
        /// Text to insert after that.
        insert: String,
    },
    /// Enter: a new line that continues a list, task list or quote and
    /// keeps the indent; on an empty list item, ends the list instead.
    Newline,
    /// Tab: indent the lines of a selection or a list item; otherwise a
    /// tab character.
    Tab,
    /// Shift+Tab: outdent the lines.
    Outdent,
    Backspace,
    Delete,
    DeleteWordBack,
    DeleteWordForward,
    DeleteLine,
    Move {
        motion: Motion,
        extend: bool,
    },
    MoveLines {
        up: bool,
    },
    DuplicateLines,
    AddCursor {
        above: bool,
    },
    /// Select the word at the cursor; then add the next match of the
    /// selection as a new cursor.
    SelectNext,
    SelectAllMatches,
    SplitIntoLines,
    SelectAll,
    /// Extend each selection to whole lines (and the next line when it is
    /// one already).
    SelectLine,
    /// Esc: with several cursors, keep only the primary (its selection
    /// too); with one, drop its selection.
    Collapse,
    /// A click: `count` 2 selects the word, 3 the line.
    Click {
        at: usize,
        how: Click,
        count: u8,
    },
    /// A drag from the last click: the primary's head goes to `at`.
    Drag {
        at: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// One cursor here.
    Set,
    /// Shift: the primary's head here.
    Extend,
    /// Alt: one more cursor here (or one less, if there is one).
    Add,
}

/// The change sets an edit made, in order.
pub type Edits = Vec<ChangeSet>;

/// `text` with `edits` applied in order (what the app does to its copy).
pub fn apply_edits(text: &str, edits: &[ChangeSet]) -> String {
    let mut out = text.to_owned();
    for cs in edits {
        out = crate::apply_changes(&out, cs.changes());
    }
    out
}

#[derive(Debug, Clone)]
pub struct Editor {
    buf: Buffer,
    sels: Selections,
    history: History,
    syntax: Syntax,
}

use history::History;
use motion::{move_sel, word_at};

impl Editor {
    pub fn new(text: &str) -> Editor {
        let buf = Buffer::new(text);
        let syntax = Syntax::new(&buf);
        Editor {
            sels: Selections::single(Selection::caret(0)),
            buf,
            history: History::default(),
            syntax,
        }
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buf
    }

    pub fn selections(&self) -> &Selections {
        &self.sels
    }

    pub fn syntax(&self) -> &Syntax {
        &self.syntax
    }

    pub fn text(&self) -> String {
        self.buf.to_string()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Put the cursors somewhere else (a host's own motion, Vim). The
    /// next edit starts a new undo step.
    pub fn set_selections(&mut self, all: Vec<Selection>, primary: usize) {
        self.sels = Selections::new(all, primary, &self.buf);
        self.history.seal();
    }

    pub fn begin_group(&mut self) {
        self.history.begin_group();
    }

    pub fn end_group(&mut self) {
        self.history.end_group();
    }

    /// Make `changes` (against the current text), then put the cursors
    /// where `after` says, given the change set made. Every change must
    /// lie inside the text, run forwards and fall on `char` boundaries;
    /// otherwise nothing changes.
    pub fn edit(
        &mut self,
        changes: Vec<Change>,
        kind: EditKind,
        now_ms: u64,
        after: impl FnOnce(&ChangeSet, &Buffer) -> Selections,
    ) -> Result<Edits, EditError> {
        for c in &changes {
            self.buf.check(c)?;
        }
        Ok(self.commit(changes, kind, now_ms, after))
    }

    /// [`Editor::edit`] for changes made from the buffer itself, valid by
    /// construction.
    fn commit(
        &mut self,
        changes: Vec<Change>,
        kind: EditKind,
        now_ms: u64,
        after: impl FnOnce(&ChangeSet, &Buffer) -> Selections,
    ) -> Edits {
        debug_assert!(changes.iter().all(|c| self.buf.check(c).is_ok()));
        let cs = ChangeSet::new(changes);
        if cs.is_empty() {
            return Vec::new();
        }
        let inverse = cs.invert(&self.buf);
        self.buf.apply(&cs);
        self.syntax.update(&self.buf);
        let mut sels = after(&cs, &self.buf);
        sels.normalize(&self.buf);
        self.history
            .record(cs.clone(), inverse, &self.sels, &sels, kind, now_ms);
        self.sels = sels;
        vec![cs]
    }

    /// A change from outside the editor (a property edit, the agent):
    /// undoable, and the cursors move with it.
    pub fn apply_external(&mut self, change: Change, now_ms: u64) -> Result<Edits, EditError> {
        self.buf.check(&change)?;
        Ok(self.commit_mapped(vec![change], now_ms))
    }

    /// Make `changes`, an edit of its own, with the cursors following it.
    fn commit_mapped(&mut self, changes: Vec<Change>, now_ms: u64) -> Edits {
        let before = self.sels.clone();
        self.commit(changes, EditKind::Other, now_ms, |cs, buf| {
            before.map(cs, buf)
        })
    }

    /// The note changed on disk: become `text` as one undoable change,
    /// the cursors kept where they were as far as they can be.
    pub fn reload(&mut self, text: &str, now_ms: u64) -> Edits {
        if self.buf.is(text) {
            return Vec::new();
        }
        let change = crate::minimal_change(&self.buf.to_string(), text);
        self.commit_mapped(vec![change], now_ms)
    }

    pub fn undo(&mut self) -> Edits {
        let Some((sets, sels)) = self.history.undo() else {
            return Vec::new();
        };
        self.replay(sets, sels)
    }

    pub fn redo(&mut self) -> Edits {
        let Some((sets, sels)) = self.history.redo() else {
            return Vec::new();
        };
        self.replay(sets, sels)
    }

    fn replay(&mut self, sets: Vec<ChangeSet>, mut sels: Selections) -> Edits {
        for cs in &sets {
            self.buf.apply(cs);
        }
        self.syntax.update(&self.buf);
        sels.normalize(&self.buf);
        self.sels = sels;
        sets
    }

    /// Run `cmd`. `now_ms` groups typing into undo steps.
    pub fn run(&mut self, cmd: Command, now_ms: u64) -> Edits {
        match cmd {
            Command::Insert(text) => self.insert(&text, now_ms),
            Command::ReplaceBefore { delete, insert } => {
                self.replace_before(delete, &insert, now_ms)
            }
            Command::Newline => self.newline(now_ms),
            Command::Tab => {
                let indent_lines = self.sels.all().iter().any(|s| {
                    !s.is_empty() || {
                        let line = self.buf.line_text(self.buf.line_of(s.head));
                        crate::blocks::list_marker_len(line.trim_start()).is_some()
                    }
                });
                if indent_lines {
                    self.indent(true, now_ms)
                } else {
                    self.insert("\t", now_ms)
                }
            }
            Command::Outdent => self.indent(false, now_ms),
            Command::Backspace => self.delete_by(now_ms, |buf, at| (buf.prev_grapheme(at), at)),
            Command::Delete => self.delete_by(now_ms, |buf, at| (at, buf.next_grapheme(at))),
            Command::DeleteWordBack => self.delete_by(now_ms, |buf, at| {
                let s = move_sel(buf, Selection::caret(at), Motion::WordLeft, false);
                (s.head, at)
            }),
            Command::DeleteWordForward => self.delete_by(now_ms, |buf, at| {
                let s = move_sel(buf, Selection::caret(at), Motion::WordRight, false);
                (at, s.head)
            }),
            Command::DeleteLine => self.delete_lines(now_ms),
            Command::Move { motion, extend } => {
                self.sels = self
                    .sels
                    .map_each(&self.buf, |s| move_sel(&self.buf, s, motion, extend));
                self.history.seal();
                Vec::new()
            }
            Command::MoveLines { up } => self.move_lines(up, now_ms),
            Command::DuplicateLines => self.duplicate_lines(now_ms),
            Command::AddCursor { above } => {
                self.add_cursor(above);
                Vec::new()
            }
            Command::SelectNext => {
                self.select_next();
                Vec::new()
            }
            Command::SelectAllMatches => {
                self.select_all_matches();
                Vec::new()
            }
            Command::SplitIntoLines => {
                self.split_into_lines();
                Vec::new()
            }
            Command::SelectAll => {
                self.set_selections(vec![Selection::new(0, self.buf.len())], 0);
                Vec::new()
            }
            Command::SelectLine => {
                let buf = &self.buf;
                // Up to the start of the line after the selection's end:
                // whole lines already selected take the next one too.
                self.sels = self.sels.map_each(buf, |s| {
                    let first = buf.line_of(s.from());
                    let last = buf.line_of(s.to());
                    Selection::new(buf.line_start(first), buf.line_start(last + 1))
                });
                self.history.seal();
                Vec::new()
            }
            Command::Collapse => {
                let p = self.sels.primary();
                let caret = if self.sels.len() > 1 {
                    p
                } else {
                    Selection::caret(p.head)
                };
                self.set_selections(vec![caret], 0);
                Vec::new()
            }
            Command::Click { at, how, count } => {
                self.click(at, how, count);
                Vec::new()
            }
            Command::Drag { at } => {
                let mut all = self.sels.all().to_vec();
                let i = self.sels.primary_index();
                all[i].head = at;
                all[i].goal = None;
                self.set_selections(all, i);
                Vec::new()
            }
        }
    }

    fn insert(&mut self, text: &str, now_ms: u64) -> Edits {
        let sels = self.sels.all().to_vec();
        // Pasted text takes the note's line breaks.
        let unix = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = unix.split('\n').collect();
        let spread = sels.len() > 1 && lines.len() == sels.len();
        let whole = self.buf.with_eol(text);
        let changes = sels
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let piece = if spread { lines[i] } else { whole.as_str() };
                Change::new(s.from(), s.to(), piece)
            })
            .collect::<Vec<_>>();
        let kind = if !text.contains(['\n', '\r']) && text.graphemes(true).count() == 1 {
            EditKind::Insert
        } else {
            EditKind::Other
        };
        self.edit_carets_after(changes, kind, now_ms)
    }

    fn replace_before(&mut self, delete: usize, insert: &str, now_ms: u64) -> Edits {
        if delete == 0 {
            return self.insert(insert, now_ms);
        }
        let text = self.buf.with_eol(insert);
        let changes = self
            .sels
            .all()
            .iter()
            .map(|s| {
                let mut from = s.from();
                for _ in 0..delete {
                    match self.buf.char_before(from) {
                        Some(c) => from -= c.len_utf8(),
                        None => break,
                    }
                }
                Change::new(from, s.to(), text.clone())
            })
            .collect();
        self.edit_carets_after(changes, EditKind::Other, now_ms)
    }

    /// Make one change per cursor; each cursor ends after its change.
    fn edit_carets_after(&mut self, changes: Vec<Change>, kind: EditKind, now_ms: u64) -> Edits {
        let ends: Vec<usize> = changes.iter().map(|c| c.to).collect();
        let primary = self.sels.primary_index().min(ends.len().saturating_sub(1));
        self.commit(changes, kind, now_ms, |cs, buf| {
            let all = ends
                .iter()
                .map(|&to| Selection::caret(cs.map_pos(to, Assoc::After)))
                .collect();
            Selections::new(all, primary, buf)
        })
    }

    fn delete_by(
        &mut self,
        now_ms: u64,
        range: impl Fn(&Buffer, usize) -> (usize, usize),
    ) -> Edits {
        let changes = self
            .sels
            .all()
            .iter()
            .map(|s| {
                let (from, to) = if s.is_empty() {
                    range(&self.buf, s.head)
                } else {
                    (s.from(), s.to())
                };
                Change::new(from, to, "")
            })
            .collect();
        self.edit_carets_after(changes, EditKind::Delete, now_ms)
    }

    fn newline(&mut self, now_ms: u64) -> Edits {
        let eol = self.buf.eol();
        let changes = self
            .sels
            .all()
            .iter()
            .map(|s| {
                let line = self.buf.line_of(s.from());
                let start = self.buf.line_start(line);
                let before = self.buf.slice(start, s.from());
                let whole = self.buf.line_text(line);
                let cont = continuation(&before);
                let at_end = s.is_empty() && s.head == self.buf.line_end(line);
                if cont.list && at_end && whole.trim_end() == before.trim_end() && cont.empty_item {
                    // An empty item: end the list.
                    Change::new(start, s.to(), cont.indent.clone())
                } else {
                    Change::new(s.from(), s.to(), format!("{eol}{}", cont.next))
                }
            })
            .collect();
        self.edit_carets_after(changes, EditKind::Other, now_ms)
    }

    /// The lines the cursors are on, each once, as `(first, last)` runs.
    fn line_runs(&self) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for s in self.sels.all() {
            let first = self.buf.line_of(s.from());
            let mut last = self.buf.line_of(s.to());
            // A selection ending at a line's start does not take that line.
            if last > first && s.to() == self.buf.line_start(last) {
                last -= 1;
            }
            match runs.last_mut() {
                Some(r) if first <= r.1 + 1 => r.1 = r.1.max(last),
                _ => runs.push((first, last)),
            }
        }
        runs
    }

    fn indent(&mut self, more: bool, now_ms: u64) -> Edits {
        let mut changes = Vec::new();
        for (first, last) in self.line_runs() {
            for line in first..=last {
                let start = self.buf.line_start(line);
                let text = self.buf.line_text(line);
                if more {
                    if !text.is_empty() {
                        changes.push(Change::new(start, start, "\t"));
                    }
                } else {
                    let n = if text.starts_with('\t') {
                        1
                    } else {
                        text.bytes().take(4).take_while(|b| *b == b' ').count()
                    };
                    if n > 0 {
                        changes.push(Change::new(start, start + n, ""));
                    }
                }
            }
        }
        let before = self.sels.clone();
        self.commit(changes, EditKind::Other, now_ms, |cs, buf| {
            before.map(cs, buf)
        })
    }

    fn line_break_after(&self, line: usize) -> String {
        self.buf
            .slice(self.buf.line_end(line), self.buf.line_start(line + 1))
    }

    fn delete_lines(&mut self, now_ms: u64) -> Edits {
        let changes = self
            .line_runs()
            .into_iter()
            .map(|(first, last)| {
                let from = self.buf.line_start(first);
                let to = self.buf.line_start(last + 1);
                // The last line: take the break before it instead.
                if to == self.buf.len() && !self.buf.slice(from, to).ends_with('\n') && first > 0 {
                    Change::new(self.buf.line_end(first - 1), to, "")
                } else {
                    Change::new(from, to, "")
                }
            })
            .collect();
        self.edit_carets_after(changes, EditKind::Other, now_ms)
    }

    fn move_lines(&mut self, up: bool, now_ms: u64) -> Edits {
        let runs = self.line_runs();
        // The empty line after a final line break stays last, so the
        // note keeps ending with one.
        let mut last_line = self.buf.line_count() - 1;
        if last_line > 0 && self.buf.line_start(last_line) == self.buf.len() {
            last_line -= 1;
        }
        if runs
            .iter()
            .any(|&(f, l)| if up { f == 0 } else { l >= last_line })
        {
            return Vec::new();
        }
        let mut changes = Vec::new();
        let mut shifts: Vec<(usize, usize, isize)> = Vec::new();
        for (first, last) in runs {
            let block = self
                .buf
                .slice(self.buf.line_start(first), self.buf.line_end(last));
            let (other, from, to, br) = if up {
                let other = first - 1;
                (
                    other,
                    self.buf.line_start(other),
                    self.buf.line_end(last),
                    self.line_break_after(other),
                )
            } else {
                let other = last + 1;
                (
                    other,
                    self.buf.line_start(first),
                    self.buf.line_end(other),
                    self.line_break_after(last),
                )
            };
            let other_text = self.buf.line_text(other);
            let moved = if up {
                format!("{block}{br}{other_text}")
            } else {
                format!("{other_text}{br}{block}")
            };
            let by = (other_text.len() + br.len()) as isize;
            // A selection of whole lines ends at the next line's start:
            // it moves with the block too.
            shifts.push((
                self.buf.line_start(first),
                self.buf.line_start(last + 1),
                if up { -by } else { by },
            ));
            changes.push(Change::new(from, to, moved));
        }
        let before = self.sels.clone();
        self.commit(changes, EditKind::Other, now_ms, |_, buf| {
            before.map_each(buf, |s| {
                let shift = |p: usize| {
                    shifts
                        .iter()
                        .find(|(f, t, _)| p >= *f && p <= *t)
                        .map_or(p, |(_, _, by)| p.saturating_add_signed(*by))
                };
                Selection::new(shift(s.anchor), shift(s.head))
            })
        })
    }

    fn duplicate_lines(&mut self, now_ms: u64) -> Edits {
        let mut changes = Vec::new();
        let mut shifts: Vec<(usize, usize, usize)> = Vec::new();
        for (first, last) in self.line_runs() {
            let (start, end) = (self.buf.line_start(first), self.buf.line_end(last));
            let br = match self.line_break_after(last) {
                b if b.is_empty() => self.buf.eol().to_owned(),
                b => b,
            };
            let copy = format!("{br}{}", self.buf.slice(start, end));
            shifts.push((start, end, copy.len()));
            changes.push(Change::new(end, end, copy));
        }
        let before = self.sels.clone();
        // The cursors go to the copy, as in Zed and VS Code.
        self.commit(changes, EditKind::Other, now_ms, |cs, buf| {
            before.map_each(buf, |s| {
                let shift = |p: usize| {
                    let mapped = cs.map_pos(p, Assoc::Before);
                    shifts
                        .iter()
                        .find(|(f, t, _)| p >= *f && p <= *t)
                        .map_or(mapped, |(_, _, by)| mapped + by)
                };
                Selection::new(shift(s.anchor), shift(s.head))
            })
        })
    }

    fn add_cursor(&mut self, above: bool) {
        let all = self.sels.all();
        let edge = if above { all.first() } else { all.last() };
        let Some(edge) = edge.copied() else { return };
        let moved = move_sel(
            &self.buf,
            Selection::caret(edge.head).with_goal(edge.goal),
            if above { Motion::Up } else { Motion::Down },
            false,
        );
        let line = self.buf.line_of(edge.head);
        let new_line = self.buf.line_of(moved.head);
        if new_line == line {
            return;
        }
        let mut sels = self.sels.clone();
        sels.push(moved, &self.buf);
        self.sels = sels;
        self.history.seal();
    }

    fn click(&mut self, at: usize, how: Click, count: u8) {
        let at = self.buf.clamp(at);
        match how {
            Click::Set => {
                let sel = match count {
                    2 => word_at(&self.buf, at)
                        .map_or(Selection::caret(at), |(f, t)| Selection::new(f, t)),
                    n if n >= 3 => {
                        let line = self.buf.line_of(at);
                        Selection::new(self.buf.line_start(line), self.buf.line_start(line + 1))
                    }
                    _ => Selection::caret(at),
                };
                self.set_selections(vec![sel], 0);
            }
            Click::Extend => {
                let mut all = self.sels.all().to_vec();
                let i = self.sels.primary_index();
                all[i].head = at;
                self.set_selections(all, i);
            }
            Click::Add => {
                let all = self.sels.all();
                if all.len() > 1
                    && let Some(i) = all.iter().position(|s| s.is_empty() && s.head == at)
                {
                    let mut rest = all.to_vec();
                    rest.remove(i);
                    let primary = rest.len() - 1;
                    self.set_selections(rest, primary);
                } else {
                    let mut sels = self.sels.clone();
                    sels.push(Selection::caret(at), &self.buf);
                    self.sels = sels;
                    self.history.seal();
                }
            }
        }
    }

    /// The primary's text, or the word under it.
    fn needle(&self) -> Option<(String, Option<(usize, usize)>)> {
        let p = self.sels.primary();
        if !p.is_empty() {
            return Some((self.buf.slice(p.from(), p.to()), None));
        }
        let (f, t) = word_at(&self.buf, p.head)?;
        Some((self.buf.slice(f, t), Some((f, t))))
    }

    fn select_next(&mut self) {
        let Some((needle, word)) = self.needle() else {
            return;
        };
        if word.is_some() {
            // First press: select the word under every caret.
            let buf = &self.buf;
            self.sels = self.sels.map_each(buf, |s| {
                if s.is_empty() {
                    word_at(buf, s.head).map_or(s, |(f, t)| Selection::new(f, t))
                } else {
                    s
                }
            });
            self.history.seal();
            return;
        }
        let text = self.buf.to_string();
        let start = self.sels.all().last().map_or(0, Selection::to);
        let taken = |f: usize| self.sels.all().iter().any(|s| s.from() == f);
        let found = text[start..]
            .match_indices(&needle)
            .map(|(i, _)| start + i)
            .chain(text[..start].match_indices(&needle).map(|(i, _)| i))
            .find(|&f| !taken(f));
        if let Some(f) = found {
            let mut sels = self.sels.clone();
            sels.push(Selection::new(f, f + needle.len()), &self.buf);
            self.sels = sels;
            self.history.seal();
        }
    }

    fn select_all_matches(&mut self) {
        let Some((needle, _)) = self.needle() else {
            return;
        };
        let text = self.buf.to_string();
        let p = self.sels.primary();
        let all: Vec<Selection> = text
            .match_indices(&needle)
            .map(|(i, _)| Selection::new(i, i + needle.len()))
            .collect();
        let primary = all
            .iter()
            .position(|s| s.from() <= p.from() && p.from() <= s.to())
            .unwrap_or(0);
        if !all.is_empty() {
            self.set_selections(all, primary);
        }
    }

    fn split_into_lines(&mut self) {
        let mut all = Vec::new();
        for s in self.sels.all() {
            let (first, last) = (self.buf.line_of(s.from()), self.buf.line_of(s.to()));
            if first == last {
                all.push(*s);
                continue;
            }
            for line in first..=last {
                let from = s.from().max(self.buf.line_start(line));
                let to = s.to().min(self.buf.line_end(line));
                if line == last && to == from && from == self.buf.line_start(line) {
                    continue;
                }
                all.push(Selection::new(from, to.max(from)));
            }
        }
        let primary = all.len().saturating_sub(1);
        self.set_selections(all, primary);
    }
}

impl Selection {
    fn with_goal(mut self, goal: Option<usize>) -> Selection {
        self.goal = goal;
        self
    }
}

/// What Enter continues from the text before the caret on its line.
struct Continuation {
    /// The leading whitespace.
    indent: String,
    /// What the next line starts with.
    next: String,
    /// A list item marker is there.
    list: bool,
    /// The item has no text yet.
    empty_item: bool,
}

fn continuation(before: &str) -> Continuation {
    let indent: String = before
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let mut rest = &before[indent.len()..];
    let mut next = indent.clone();
    // Quote marks, kept as typed.
    while let Some(r) = rest.strip_prefix('>') {
        let r2 = r.strip_prefix(' ').unwrap_or(r);
        next.push_str(&rest[..rest.len() - r2.len()]);
        rest = r2;
    }
    let mut list = false;
    if let Some(n) = crate::blocks::list_marker_len(rest) {
        list = true;
        let marker = &rest[..n];
        let trimmed = marker.trim_end();
        let space = &marker[trimmed.len()..];
        let bumped = match trimmed.strip_suffix(['.', ')']) {
            Some(num) if num.chars().all(|c| c.is_ascii_digit()) => {
                let delim = &trimmed[num.len()..];
                format!("{}{delim}", num.parse::<u64>().unwrap_or(0) + 1)
            }
            _ => trimmed.to_owned(),
        };
        next.push_str(&bumped);
        next.push_str(space);
        rest = &rest[n..];
        if let Some(r) = rest
            .strip_prefix("[ ] ")
            .or_else(|| rest.strip_prefix("[x] "))
            .or_else(|| rest.strip_prefix("[X] "))
        {
            next.push_str("[ ] ");
            rest = r;
        }
    }
    Continuation {
        indent,
        empty_item: rest.trim().is_empty(),
        next,
        list,
    }
}

#[cfg(test)]
mod tests;
