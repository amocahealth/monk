//! Whole-note source mode over a plain textarea, with the
//! [editor engine](crate::engine) as its model: the engine keeps the undo
//! history (so undo survives the textarea being drawn again) and runs Vim
//! ([`vim::drive`]). The textarea stays the input surface: it types,
//! selects, scrolls and handles input methods itself.
//!
//! The host tells [`Source`] what the textarea did ([`Source::typed`],
//! [`Source::caret_moved`]) and asks it to act ([`Source::key`],
//! [`Source::undo`], [`Source::redo`]). Each action answers with an
//! [`Outcome`]: the edits for the host's own copy of the text, and what to
//! write into the textarea so it shows the engine's text.

use unicode_segmentation::UnicodeSegmentation;

use crate::engine::{self, EditError, EditKind, Editor, Edits, Selection, Selections};
use crate::vim::{self, Driven, Key, Mode, Vim};
use crate::{Change, minimal_change};

/// What to do after an action.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "the edits keep the host's copy of the text in step"]
pub struct Outcome {
    /// Edits to apply to the host's copy of the text, in order.
    pub edits: Edits,
    /// Write this into the textarea (bytes against its text before the
    /// action), when the text changed other than by typing in it.
    pub write: Option<Change>,
    /// Then select these bytes of the new text: the caret when they are
    /// equal; the character under Vim's block caret; Visual mode's range.
    pub select: (usize, usize),
}

/// Source mode's state: the engine and the Vim keys.
#[derive(Debug, Clone)]
pub struct Source {
    ed: Editor,
    vim: Option<Vim>,
}

impl Source {
    /// Source mode over `text`, the caret at the start; with Vim keys when
    /// `vim` is set (starting in Normal mode).
    pub fn new(text: &str, vim: bool) -> Source {
        Source {
            ed: Editor::new(text),
            vim: vim.then(Vim::new),
        }
    }

    /// The text.
    pub fn text(&self) -> String {
        self.ed.text()
    }

    /// Whether the text is `text` (the note the host shows).
    pub fn holds(&self, text: &str) -> bool {
        self.ed.buffer().is(text)
    }

    /// What the textarea should show selected now (see
    /// [`Outcome::select`]).
    pub fn selection(&self) -> (usize, usize) {
        self.shown_selection(&self.ed.text())
    }

    /// The caret (the primary cursor's head).
    pub fn caret(&self) -> usize {
        self.ed.selections().primary().head
    }

    /// Vim's mode, when Vim keys are on.
    pub fn vim_mode(&self) -> Option<Mode> {
        self.vim.as_ref().map(|v| v.mode)
    }

    /// Whether the textarea takes a key itself: always without Vim, and in
    /// Vim's Insert mode.
    pub fn typing(&self) -> bool {
        self.vim_mode().is_none_or(|m| m == Mode::Insert)
    }

    /// The textarea now holds `value`: the user typed, deleted, pasted or
    /// cut. Typing in one place merges into one undo step, as in any
    /// editor; the caret goes after the change.
    #[must_use = "the edits keep the host's copy of the text in step"]
    pub fn typed(&mut self, value: &str, now_ms: u64) -> Edits {
        if self.ed.buffer().is(value) {
            return Vec::new();
        }
        let change = minimal_change(&self.ed.text(), value);
        let kind = typing_kind(&change, &self.ed.text());
        let caret = change.from + change.insert.len();
        self.ed
            .edit(vec![change], kind, now_ms, |_, _| {
                Selections::single(Selection::caret(caret))
            })
            .unwrap_or_default()
    }

    /// The caret moved in the textarea (a click, an arrow key) to byte
    /// `at`. The next typing starts a new undo step. In Vim's Normal and
    /// Visual modes the caret is Vim's, so only clicks (`click`) move it.
    pub fn caret_moved(&mut self, at: usize, click: bool) {
        if !click && !self.typing() {
            return;
        }
        let at = self.ed.buffer().clamp(at);
        self.ed.set_selections(vec![Selection::caret(at)], 0);
    }

    /// A key for Vim. `None` when the textarea should take the key itself
    /// (no Vim, or Insert mode); otherwise what Vim did.
    pub fn key(&mut self, key: Key, now_ms: u64) -> Result<Option<Outcome>, EditError> {
        let Some(vim) = &mut self.vim else {
            return Ok(None);
        };
        let before = self.ed.text();
        match vim::drive(vim, &mut self.ed, key, now_ms)? {
            Driven::Pass => Ok(None),
            Driven::Done(edits) => Ok(Some(self.outcome(&before, edits))),
        }
    }

    /// Undo the last step (`Mod+Z`, Vim's `u`).
    pub fn undo(&mut self) -> Outcome {
        let before = self.ed.text();
        let edits = self.ed.undo();
        self.outcome(&before, edits)
    }

    /// Redo the last undone step (`Mod+Shift+Z`, `Mod+Y`).
    pub fn redo(&mut self) -> Outcome {
        let before = self.ed.text();
        let edits = self.ed.redo();
        self.outcome(&before, edits)
    }

    /// The note changed on disk while it was clean: become `text`, as an
    /// undoable step. What to write into the textarea.
    pub fn reload(&mut self, text: &str, now_ms: u64) -> Outcome {
        let before = self.ed.text();
        let edits = self.ed.reload(text, now_ms);
        self.outcome(&before, edits)
    }

    fn outcome(&self, before: &str, edits: Edits) -> Outcome {
        let after = engine::apply_edits(before, &edits);
        let write = (after != before).then(|| minimal_change(before, &after));
        Outcome {
            edits,
            write,
            select: self.shown_selection(&after),
        }
    }

    /// What the textarea should show selected, in `text` (the new text).
    fn shown_selection(&self, text: &str) -> (usize, usize) {
        let caret = self.caret().min(text.len());
        match self.vim_mode() {
            None | Some(Mode::Insert) => (caret, caret),
            // A block caret: the character under it, selected.
            Some(Mode::Normal) => vim::selection(text, caret, caret, false),
            Some(Mode::Visual { anchor, line }) => vim::selection(text, anchor, caret, line),
        }
    }
}

/// How typing `change` into `text` groups for undo.
fn typing_kind(change: &Change, text: &str) -> EditKind {
    let one_grapheme = |s: &str| !s.contains(['\n', '\r']) && s.graphemes(true).count() == 1;
    if change.from == change.to && one_grapheme(&change.insert) {
        EditKind::Insert
    } else if change.insert.is_empty() && one_grapheme(&text[change.from..change.to]) {
        EditKind::Delete
    } else {
        EditKind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Type `typed` at the end, one character at a time, 10 ms apart.
    fn type_text(s: &mut Source, typed: &str, start_ms: u64) -> u64 {
        let mut now = start_ms;
        for c in typed.chars() {
            let mut t = s.text();
            t.insert(s.caret(), c);
            let _ = s.typed(&t, now);
            now += 10;
        }
        now
    }

    #[test]
    fn typing_is_one_undo_step_and_undo_says_what_to_write() {
        let mut s = Source::new("hello", false);
        s.caret_moved(5, true);
        let now = type_text(&mut s, " world", 0);
        assert_eq!(s.text(), "hello world");
        let out = s.undo();
        assert_eq!(s.text(), "hello");
        assert_eq!(out.write, Some(Change::new(5, 11, "")));
        assert_eq!(out.select, (5, 5));
        assert_eq!(engine::apply_edits("hello world", &out.edits), "hello");
        let out = s.redo();
        assert_eq!(s.text(), "hello world");
        assert_eq!(out.write, Some(Change::new(5, 5, " world")));
        // Typing after a caret move is a new step.
        s.caret_moved(0, true);
        let _ = type_text(&mut s, ">", now);
        let _ = s.undo();
        assert_eq!(s.text(), "hello world");
    }

    #[test]
    fn a_paste_is_a_step_of_its_own() {
        let mut s = Source::new("", false);
        let _ = type_text(&mut s, "ab", 0);
        let _ = s.typed("ab pasted text", 30);
        let _ = s.undo();
        assert_eq!(s.text(), "ab");
    }

    #[test]
    fn vim_keys_edit_and_undo_through_the_engine() {
        let text = "one two\n";
        let mut s = Source::new(text, true);
        assert!(!s.typing());
        let out = s.key(Key::Char('d'), 0).unwrap();
        assert_eq!(out.map(|o| o.write), Some(None), "d waits for a motion");
        let out = s.key(Key::Char('w'), 10).unwrap().unwrap();
        assert_eq!(s.text(), "two\n");
        assert_eq!(out.write, Some(Change::new(0, 4, "")));
        assert_eq!(out.select, (0, 1), "the block caret on `t`");
        let out = s.key(Key::Char('u'), 20).unwrap().unwrap();
        assert_eq!(s.text(), text, "u is the engine's undo");
        assert_eq!(out.write, Some(Change::new(0, 0, "one ")));
        // `A`, typing in the textarea, Esc: one step.
        let _ = s.key(Key::Char('A'), 30).unwrap();
        assert!(s.typing());
        assert_eq!(
            s.key(Key::Char('x'), 40).unwrap(),
            None,
            "Insert mode types"
        );
        let _ = type_text(&mut s, "!!", 50);
        let _ = s.key(Key::Esc, 80).unwrap();
        assert_eq!(s.text(), "one two!!\n");
        let _ = s.key(Key::Char('u'), 90).unwrap();
        assert_eq!(s.text(), text);
    }

    #[test]
    fn arrows_move_vims_caret_only_in_insert_mode() {
        let mut s = Source::new("abc", true);
        s.caret_moved(2, false);
        assert_eq!(s.caret(), 0, "Normal mode: the caret is Vim's");
        s.caret_moved(2, true);
        assert_eq!(s.caret(), 2, "a click moves it");
    }

    #[test]
    fn a_reload_is_undoable_and_written_into_the_textarea() {
        let mut s = Source::new("a\nb\n", false);
        let out = s.reload("a\nB\n", 0);
        assert_eq!(out.write, Some(Change::new(2, 3, "B")));
        let _ = s.undo();
        assert_eq!(s.text(), "a\nb\n");
    }

    #[test]
    fn typing_kinds() {
        assert_eq!(typing_kind(&Change::new(1, 1, "é"), "ab"), EditKind::Insert);
        assert_eq!(
            typing_kind(&Change::new(1, 1, "👍🏽"), "ab"),
            EditKind::Insert
        );
        assert_eq!(typing_kind(&Change::new(1, 1, "\n"), "ab"), EditKind::Other);
        assert_eq!(typing_kind(&Change::new(0, 1, ""), "ab"), EditKind::Delete);
        assert_eq!(typing_kind(&Change::new(0, 2, ""), "ab"), EditKind::Other);
        assert_eq!(typing_kind(&Change::new(0, 1, "x"), "ab"), EditKind::Other);
    }
}
