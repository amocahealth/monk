//! The editor engine ([ADR 0023](../../../../docs/adr/0023-rust-editor-engine.md)):
//! a note's text as a rope, any number of cursors, undo and redo, and
//! Markdown syntax kept up to date as the text changes. No GUI: the
//! desktop app sends [`Command`]s and draws [`display`] lines.
//!
//! Every edit returns the [`ChangeSet`]s it made, in order, so the app can
//! keep its own copy of the text (the one it saves) in step.

pub mod buffer;
pub mod change;
pub mod code;
mod coding;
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

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::Change;
use history::History;
use motion::{move_sel, word_at};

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
    /// Delete the selection, or the grapheme before each caret.
    Backspace,
    /// Delete the selection, or the grapheme after each caret.
    Delete,
    /// Delete to the start of the word before each caret.
    DeleteWordBack,
    /// Delete to the end of the word after each caret.
    DeleteWordForward,
    /// Delete the lines the cursors are on.
    DeleteLine,
    /// Move every cursor.
    Move {
        /// Where to.
        motion: Motion,
        /// Keep each anchor (Shift): select as it moves.
        extend: bool,
    },
    /// Alt+Up/Down: swap the cursors' lines with the line above or below.
    MoveLines {
        /// Up rather than down.
        up: bool,
    },
    /// Copy the cursors' lines below themselves; the cursors go to the copy.
    DuplicateLines,
    /// One more cursor on the line above or below the outermost one.
    AddCursor {
        /// Above rather than below.
        above: bool,
    },
    /// Select the word at the cursor; then add the next match of the
    /// selection as a new cursor.
    SelectNext,
    /// A cursor on every match of the selection (or the word at it).
    SelectAllMatches,
    /// One cursor per line of each multi-line selection.
    SplitIntoLines,
    /// Select the whole note.
    SelectAll,
    /// Extend each selection to whole lines (and the next line when it is
    /// one already).
    SelectLine,
    /// Esc: with several cursors, keep only the primary (its selection
    /// too); with one, drop its selection.
    Collapse,
    /// A click: `count` 2 selects the word, 3 the line.
    Click {
        /// The byte offset clicked.
        at: usize,
        /// With Shift, Alt or neither.
        how: Click,
        /// 1, 2 or 3 for a single, double or triple click.
        count: u8,
    },
    /// A drag from the last click: the primary's head goes to `at`.
    Drag {
        /// The byte offset under the pointer.
        at: usize,
    },
    /// Ctrl+/: comment the cursors' lines, or uncomment them.
    ToggleComment,
    /// Shift+Alt+Right: grow each selection to the syntax node around it.
    ExpandSelection,
    /// Shift+Alt+Left: back to the selection before the last expand.
    ShrinkSelection,
    /// Ctrl+Shift+\\: each caret to the bracket matching the one at it.
    MatchBracket,
}

/// What kind of click a [`Command::Click`] is.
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
#[must_use]
pub fn apply_edits(text: &str, edits: &[ChangeSet]) -> String {
    let mut out = text.to_owned();
    for cs in edits {
        out = crate::apply_changes(&out, cs.changes());
    }
    out
}

/// A note being edited: its text, cursors, undo history and syntax.
#[derive(Debug, Clone)]
pub struct Editor {
    buf: Buffer,
    sels: Selections,
    history: History,
    syntax: Syntax,
    /// Selections before each expand, for shrink.
    grown: Vec<Selections>,
}

impl Editor {
    /// An editor over `text`, the caret at its start.
    pub fn new(text: &str) -> Editor {
        Editor::with_lang(
            text,
            crate::lang::by_id("markdown").unwrap_or_else(crate::lang::plain),
        )
    }

    /// An editor over `text` in `lang` (a code file, or a note when
    /// `lang` is Markdown), the caret at its start.
    pub fn with_lang(text: &str, lang: &'static crate::lang::Lang) -> Editor {
        let buf = Buffer::new(text);
        let syntax = Syntax::for_lang(lang, &buf);
        Editor {
            sels: Selections::single(Selection::caret(0)),
            buf,
            history: History::default(),
            syntax,
            grown: Vec::new(),
        }
    }

    /// The text.
    pub fn buffer(&self) -> &Buffer {
        &self.buf
    }

    /// The cursors.
    pub fn selections(&self) -> &Selections {
        &self.sels
    }

    /// The syntax of the text (Markdown for a note).
    pub fn syntax(&self) -> &Syntax {
        &self.syntax
    }

    /// The text, copied out.
    pub fn text(&self) -> String {
        self.buf.to_string()
    }

    /// There is a step to undo.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// There is a step to redo.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Put the cursors somewhere else (a host's own motion, Vim). The
    /// next edit starts a new undo step.
    pub fn set_selections(&mut self, all: Vec<Selection>, primary: usize) {
        self.sels = Selections::new(all, primary, &self.buf);
        self.grown.clear();
        self.history.seal();
    }

    /// Edits until the matching [`Editor::end_group`] are one undo step
    /// (Vim's Insert mode). Groups nest.
    pub fn begin_group(&mut self) {
        self.history.begin_group();
    }

    /// Close the group [`Editor::begin_group`] opened.
    pub fn end_group(&mut self) {
        self.history.end_group();
    }

    /// Make `changes` (against the current text), then put the cursors
    /// where `after` says, given the change set made. Every change must
    /// lie inside the text, run forwards and fall on `char` boundaries;
    /// otherwise nothing changes.
    #[must_use = "the edits keep the host's copy of the text in step"]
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
        self.syntax.will_change(&self.buf, &cs);
        self.buf.apply(&cs);
        self.syntax.update(&self.buf);
        let mut sels = after(&cs, &self.buf);
        sels.normalize(&self.buf);
        self.history
            .record(cs.clone(), inverse, &self.sels, &sels, kind, now_ms);
        self.sels = sels;
        self.grown.clear();
        vec![cs]
    }

    /// A change from outside the editor (a property edit, the agent):
    /// undoable, and the cursors move with it.
    #[must_use = "the edits keep the host's copy of the text in step"]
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
    #[must_use = "the edits keep the host's copy of the text in step"]
    pub fn reload(&mut self, text: &str, now_ms: u64) -> Edits {
        if self.buf.is(text) {
            return Vec::new();
        }
        let change = crate::minimal_change(&self.buf.to_string(), text);
        self.commit_mapped(vec![change], now_ms)
    }

    /// Take back the last step; the cursors go back to where they were.
    #[must_use = "the edits keep the host's copy of the text in step"]
    pub fn undo(&mut self) -> Edits {
        let Some((sets, sels)) = self.history.undo() else {
            return Vec::new();
        };
        self.replay(sets, sels)
    }

    /// Make the last undone step again.
    #[must_use = "the edits keep the host's copy of the text in step"]
    pub fn redo(&mut self) -> Edits {
        let Some((sets, sels)) = self.history.redo() else {
            return Vec::new();
        };
        self.replay(sets, sels)
    }

    fn replay(&mut self, sets: Vec<ChangeSet>, mut sels: Selections) -> Edits {
        for cs in &sets {
            self.syntax.will_change(&self.buf, cs);
            self.buf.apply(cs);
        }
        self.syntax.update(&self.buf);
        sels.normalize(&self.buf);
        self.sels = sels;
        sets
    }

    /// Run `cmd`. `now_ms` groups typing into undo steps.
    #[must_use = "the edits keep the host's copy of the text in step"]
    pub fn run(&mut self, cmd: Command, now_ms: u64) -> Edits {
        match cmd {
            Command::ReplaceBefore { delete, insert } => {
                self.replace_before(delete, &insert, now_ms)
            }
            Command::Insert(text) if !self.is_note() && text.chars().count() == 1 => {
                let ch = text.chars().next().unwrap_or(' ');
                match self.code_char(ch, now_ms) {
                    Some(edits) => edits,
                    None => self.insert(&text, now_ms),
                }
            }
            Command::Insert(text) => self.insert(&text, now_ms),
            Command::Newline if !self.is_note() => self.code_newline(now_ms),
            Command::Newline => self.newline(now_ms),
            Command::Tab if !self.is_note() => self.code_tab(now_ms),
            Command::Tab => self.tab(now_ms),
            Command::Outdent if !self.is_note() => self.code_indent(false, now_ms),
            Command::Outdent => self.indent(false, now_ms),
            Command::Backspace if !self.is_note() => match self.code_backspace_pair(now_ms) {
                Some(edits) => edits,
                None => self.delete_by(now_ms, |buf, at| (buf.prev_grapheme(at), at)),
            },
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
                self.move_carets(motion, extend);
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
                self.select_line();
                Vec::new()
            }
            Command::Collapse => {
                self.collapse();
                Vec::new()
            }
            Command::Click { at, how, count } => {
                self.click(at, how, count);
                Vec::new()
            }
            Command::Drag { at } => {
                self.drag(at);
                Vec::new()
            }
            Command::ToggleComment => self.toggle_comment(now_ms),
            Command::ExpandSelection => {
                self.expand_selection();
                Vec::new()
            }
            Command::ShrinkSelection => {
                self.shrink_selection();
                Vec::new()
            }
            Command::MatchBracket => {
                self.match_bracket();
                Vec::new()
            }
        }
    }

    /// Tab indents list items and selected lines; elsewhere it types a
    /// tab.
    fn tab(&mut self, now_ms: u64) -> Edits {
        let indent_lines = self.sels.as_slice().iter().any(|s| {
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

    fn move_carets(&mut self, motion: Motion, extend: bool) {
        self.sels = self
            .sels
            .map_each(&self.buf, |s| move_sel(&self.buf, s, motion, extend));
        self.history.seal();
    }

    /// Up to the start of the line after each selection's end: whole
    /// lines already selected take the next one too.
    fn select_line(&mut self) {
        let buf = &self.buf;
        self.sels = self.sels.map_each(buf, |s| {
            let first = buf.line_of(s.from());
            let last = buf.line_of(s.to());
            Selection::new(buf.line_start(first), buf.line_start(last + 1))
        });
        self.history.seal();
    }

    fn collapse(&mut self) {
        let p = self.sels.primary();
        let caret = if self.sels.len() > 1 {
            p
        } else {
            Selection::caret(p.head)
        };
        self.set_selections(vec![caret], 0);
    }

    /// The primary's head follows a drag.
    fn drag(&mut self, at: usize) {
        let mut all = self.sels.as_slice().to_vec();
        let i = self.sels.primary_index();
        all[i].head = at;
        all[i].goal = None;
        self.set_selections(all, i);
    }

    fn insert(&mut self, text: &str, now_ms: u64) -> Edits {
        let sels = self.sels.as_slice().to_vec();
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
            .as_slice()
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
            .as_slice()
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
            .as_slice()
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
        for s in self.sels.as_slice() {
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
        let all = self.sels.as_slice();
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
                        .map_or(Selection::caret(at), |w| Selection::new(w.start, w.end)),
                    n if n >= 3 => {
                        let line = self.buf.line_of(at);
                        Selection::new(self.buf.line_start(line), self.buf.line_start(line + 1))
                    }
                    _ => Selection::caret(at),
                };
                self.set_selections(vec![sel], 0);
            }
            Click::Extend => {
                let mut all = self.sels.as_slice().to_vec();
                let i = self.sels.primary_index();
                all[i].head = at;
                self.set_selections(all, i);
            }
            Click::Add => {
                let all = self.sels.as_slice();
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

    /// The primary's text, or the word under it (and where it is).
    fn needle(&self) -> Option<(String, Option<Range<usize>>)> {
        let p = self.sels.primary();
        if !p.is_empty() {
            return Some((self.buf.slice(p.from(), p.to()), None));
        }
        let word = word_at(&self.buf, p.head)?;
        Some((self.buf.slice(word.start, word.end), Some(word)))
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
                    word_at(buf, s.head).map_or(s, |w| Selection::new(w.start, w.end))
                } else {
                    s
                }
            });
            self.history.seal();
            return;
        }
        let text = self.buf.to_string();
        let start = self.sels.as_slice().last().map_or(0, Selection::to);
        let taken = |f: usize| self.sels.as_slice().iter().any(|s| s.from() == f);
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
        for s in self.sels.as_slice() {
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
