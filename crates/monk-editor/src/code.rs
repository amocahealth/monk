//! The code editor's model, behind the desktop's code view: the editor
//! engine over one file, the hidden textarea's sync (typing, input
//! methods, copy and paste), the keys, clicks, find and replace, and the
//! window of lines being drawn. No GUI: the view forwards events here and
//! draws what [`CodeEditor::view`] returns.

use std::ops::Range;

use crate::Change;
use crate::complete::Popup;
use crate::engine::display::{self, Cache, Chunk, Mark, Options};
use crate::engine::input::{Effect, InputSync, Reset};
use crate::engine::{Assoc, Click, Command, Editor, Edits, Motion, Selection};
use crate::find::{self, Query};
use crate::lang::{self, Lang};
use crate::snippet;

/// Pixels per line in the view: lines have a fixed height, so the
/// window of lines in view follows from the scroll position.
pub const LINE_PX: f64 = 20.0;

/// Lines drawn above and below the ones in view.
const OVERSCAN: usize = 40;

/// A key as the page reports it: the DOM `key` value and the modifiers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyPress {
    /// `"a"`, `"Enter"`, `"ArrowLeft"`, ...
    pub key: String,
    /// Ctrl, or Cmd on macOS.
    pub mod_key: bool,
    /// Shift.
    pub shift: bool,
    /// Alt (Option).
    pub alt: bool,
}

impl KeyPress {
    /// A key with modifiers written as in `"Mod+Shift+K"`.
    pub fn parse(chord: &str) -> KeyPress {
        let mut k = KeyPress::default();
        let parts: Vec<&str> = chord.split('+').collect();
        let (last, mods) = parts.split_last().map_or(("", &[][..]), |(l, m)| (*l, m));
        for m in mods {
            match *m {
                "Mod" | "Ctrl" | "Cmd" => k.mod_key = true,
                "Shift" => k.shift = true,
                "Alt" => k.alt = true,
                _ => {}
            }
        }
        k.key = if last.is_empty() {
            "+".into()
        } else {
            last.into()
        };
        k
    }
}

/// What a key asks for, besides an editor command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// An editor command.
    Run(Command),
    /// Undo, or redo.
    Undo,
    /// Redo.
    Redo,
    /// Open the find bar (with replace).
    Find {
        /// Show the replace field too.
        replace: bool,
    },
    /// The next (or previous) match.
    FindNext {
        /// Backwards.
        back: bool,
    },
    /// Ask for a line to go to.
    GoToLine,
    /// Ask the language server for completions (Ctrl+Space).
    Complete,
    /// Insert the selected completion (Enter or Tab while the list is
    /// open).
    Accept,
    /// Show what is under the caret (Ctrl+K Ctrl+I).
    Hover,
    /// Go to the definition (F12).
    Definition,
    /// List the references (Shift+F12).
    References,
    /// Rename the symbol (F2).
    Rename,
    /// Format the file (Shift+Alt+F).
    Format,
    /// Offer code actions (Ctrl+.).
    CodeActions,
    /// The caret went to the next (or previous) problem (F8): show it.
    NextProblem {
        /// Backwards.
        back: bool,
    },
}

/// The editor's own keys, VS Code and Zed style. `None`: not ours (the
/// key types text, or the app's own shortcut takes it).
pub fn action_for(k: &KeyPress) -> Option<Action> {
    use Action::Run;
    let m = |motion| {
        Some(Run(Command::Move {
            motion,
            extend: k.shift,
        }))
    };
    let lower = k.key.to_lowercase();
    match (k.mod_key, k.alt, lower.as_str()) {
        (false, false, "arrowleft") => m(Motion::Left),
        (false, false, "arrowright") => m(Motion::Right),
        (false, false, "arrowup") => m(Motion::Up),
        (false, false, "arrowdown") => m(Motion::Down),
        (true, false, "arrowleft") => m(Motion::WordLeft),
        (true, false, "arrowright") => m(Motion::WordRight),
        (false, false, "home") => m(Motion::LineStart),
        (false, false, "end") => m(Motion::LineEnd),
        (true, false, "home") => m(Motion::DocStart),
        (true, false, "end") => m(Motion::DocEnd),
        (false, false, "pageup") => m(Motion::PageUp(30)),
        (false, false, "pagedown") => m(Motion::PageDown(30)),
        (false, true, "arrowup") if k.shift => Some(Run(Command::DuplicateLines)),
        (false, true, "arrowdown") if k.shift => Some(Run(Command::DuplicateLines)),
        (false, true, "arrowup") => Some(Run(Command::MoveLines { up: true })),
        (false, true, "arrowdown") => Some(Run(Command::MoveLines { up: false })),
        (false, true, "arrowright") if k.shift => Some(Run(Command::ExpandSelection)),
        (false, true, "arrowleft") if k.shift => Some(Run(Command::ShrinkSelection)),
        (true, true, "arrowup") => Some(Run(Command::AddCursor { above: true })),
        (true, true, "arrowdown") => Some(Run(Command::AddCursor { above: false })),
        (false, true, "i") if k.shift => Some(Run(Command::SplitIntoLines)),
        (false, false, "backspace") => Some(Run(Command::Backspace)),
        (false, false, "delete") => Some(Run(Command::Delete)),
        (true, false, "backspace") => Some(Run(Command::DeleteWordBack)),
        (true, false, "delete") => Some(Run(Command::DeleteWordForward)),
        (true, false, "k") if k.shift => Some(Run(Command::DeleteLine)),
        (false, false, "enter") if !k.shift => Some(Run(Command::Newline)),
        (false, false, "tab") if k.shift => Some(Run(Command::Outdent)),
        (false, false, "tab") => Some(Run(Command::Tab)),
        (true, false, "]") => Some(Run(Command::Tab)),
        (true, false, "[") => Some(Run(Command::Outdent)),
        (true, false, "/") => Some(Run(Command::ToggleComment)),
        (true, false, "\\" | "|") if k.shift => Some(Run(Command::MatchBracket)),
        (true, false, "d") => Some(Run(Command::SelectNext)),
        (true, false, "l") if k.shift => Some(Run(Command::SelectAllMatches)),
        (true, false, "l") => Some(Run(Command::SelectLine)),
        (true, false, "a") => Some(Run(Command::SelectAll)),
        (true, false, "z") if k.shift => Some(Action::Redo),
        (true, false, "z") => Some(Action::Undo),
        (true, false, "y") => Some(Action::Redo),
        (true, false, "f") if !k.shift => Some(Action::Find { replace: false }),
        (true, false, "h") => Some(Action::Find { replace: true }),
        (false, false, "f3") => Some(Action::FindNext { back: k.shift }),
        (true, false, "g") => Some(Action::GoToLine),
        (true, false, " " | "space") => Some(Action::Complete),
        (false, false, "f12") if k.shift => Some(Action::References),
        (false, false, "f12") => Some(Action::Definition),
        (false, false, "f2") => Some(Action::Rename),
        (false, true, "f") if k.shift => Some(Action::Format),
        (true, false, ".") => Some(Action::CodeActions),
        (false, false, "f8") => Some(Action::NextProblem { back: k.shift }),
        _ => None,
    }
}

/// The find bar's state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindState {
    /// What is searched for.
    pub query: Query,
    /// The replacement.
    pub replace: String,
    /// Show the replace field.
    pub replacing: bool,
    /// Matches in the file, as byte ranges.
    pub matches: Vec<(usize, usize)>,
    /// The match the primary cursor is on.
    pub current: Option<usize>,
    /// Why the pattern is wrong, if it is.
    pub error: Option<String>,
}

/// What a step changed, for the view to act on.
#[derive(Debug, Default)]
#[must_use = "edits change the file, and a reset must reach the page"]
pub struct Step {
    /// The changes made to the text (the host's copy follows them).
    pub edits: Edits,
    /// A reset for the hidden textarea, to send to the page.
    pub reset: Option<Reset>,
    /// The key was the editor's: keep it from the page and the app.
    pub handled: bool,
    /// The view should bring the primary caret into view.
    pub reveal: bool,
    /// A UI action the host shows (the find bar, go to line).
    pub ui: Option<Action>,
}

/// A snippet being filled in: its remaining tab stops, as byte ranges
/// that follow the edits made since.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SnippetSession {
    stops: Vec<Vec<(usize, usize)>>,
    at: usize,
}

/// One file in the code editor.
#[derive(Debug)]
pub struct CodeEditor {
    ed: Editor,
    input: InputSync,
    cache: Cache,
    window: Range<usize>,
    /// The find bar, when open.
    pub find: Option<FindState>,
    /// The completion list, when open.
    pub completion: Option<Popup>,
    problems: Vec<(usize, usize, Mark)>,
    snippet: Option<SnippetSession>,
    chord: bool,
}

impl CodeEditor {
    /// The file at `path` (its language from the name) holding `text`.
    pub fn new(path: &str, text: &str) -> CodeEditor {
        CodeEditor::with_lang(lang::for_path(path), text)
    }

    /// `text` in `lang`.
    pub fn with_lang(lang: &'static Lang, text: &str) -> CodeEditor {
        CodeEditor {
            ed: Editor::with_lang(text, lang),
            input: InputSync::new(),
            cache: Cache::default(),
            window: 0..80,
            find: None,
            completion: None,
            problems: Vec::new(),
            snippet: None,
            chord: false,
        }
    }

    /// The engine.
    pub fn editor(&self) -> &Editor {
        &self.ed
    }

    /// The language.
    pub fn lang(&self) -> &'static Lang {
        self.ed.lang()
    }

    /// The text.
    pub fn text(&self) -> String {
        self.ed.text()
    }

    /// It holds exactly `text`.
    pub fn holds(&self, text: &str) -> bool {
        self.ed.buffer().is(text)
    }

    /// Text being composed by an input method.
    pub fn preedit(&self) -> &str {
        self.input.preedit()
    }

    /// The primary caret's line and column (0-based; the column in
    /// characters), for the status bar and the textarea's place.
    pub fn caret(&self) -> (usize, usize) {
        let buf = self.ed.buffer();
        let head = self.ed.selections().primary().head;
        let line = buf.line_of(head);
        let col = buf.slice(buf.line_start(line), head).chars().count();
        (line, col)
    }

    /// How many cursors there are.
    pub fn cursors(&self) -> usize {
        self.ed.selections().len()
    }

    /// The view scrolled: `top` pixels down, `height` pixels tall.
    /// Whether the lines to draw changed.
    pub fn scrolled(&mut self, top: f64, height: f64) -> bool {
        let first = (top.max(0.0) / LINE_PX) as usize;
        let shown = (height.max(LINE_PX) / LINE_PX).ceil() as usize;
        let want = first.saturating_sub(OVERSCAN)..first + shown + OVERSCAN;
        // Move only when the view nears the drawn edge, so small scrolls
        // draw nothing new.
        let inside = want.start >= self.window.start && want.end <= self.window.end;
        if inside && !self.window.is_empty() {
            return false;
        }
        self.window = first.saturating_sub(OVERSCAN * 2)..first + shown + OVERSCAN * 2;
        true
    }

    /// What to draw: chunks of lines (those outside the window are
    /// placeholders of the same height).
    pub fn view(&mut self) -> Vec<Chunk> {
        let preedit = self.input.preedit().to_owned();
        let opts = Options {
            preedit: (!preedit.is_empty()).then_some(preedit.as_str()),
            window: Some(self.window.clone()),
            ..Options::default()
        };
        let mut chunks = display::chunks(&self.ed, &opts, &mut self.cache).0;
        display::mark_problems(&mut chunks, self.ed.buffer(), &self.problems);
        chunks
    }

    /// The problems a language server reported, as byte ranges (they move
    /// with the text on the host's side).
    pub fn set_problems(&mut self, mut problems: Vec<(usize, usize, Mark)>) {
        let len = self.ed.buffer().len();
        for p in &mut problems {
            p.0 = p.0.min(len);
            p.1 = p.1.clamp(p.0, len);
        }
        problems.sort_unstable();
        self.problems = problems;
    }

    /// The byte offset of the primary caret.
    pub fn caret_offset(&self) -> usize {
        self.ed.selections().primary().head
    }

    /// The primary selection, as bytes `from..to`.
    pub fn selection(&self) -> (usize, usize) {
        let p = self.ed.selections().primary();
        (p.from(), p.to())
    }

    /// The word under the primary caret, as bytes (empty at a non-word
    /// place).
    pub fn word_at_caret(&self) -> (usize, usize) {
        let buf = self.ed.buffer();
        let at = self.caret_offset();
        let line = buf.line_of(at);
        let start = buf.line_start(line);
        let text = buf.slice(start, buf.line_end(line));
        let rel = at - start;
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let a = text[..rel]
            .char_indices()
            .rev()
            .take_while(|(_, c)| word(*c))
            .last()
            .map_or(rel, |(i, _)| i);
        let b = text[rel..]
            .char_indices()
            .find(|(_, c)| !word(*c))
            .map_or(text.len(), |(i, _)| rel + i);
        (start + a, start + b)
    }

    /// The text of bytes `from..to`.
    pub fn slice(&self, from: usize, to: usize) -> String {
        let buf = self.ed.buffer();
        buf.slice(buf.clamp(from), buf.clamp(to))
    }

    /// The character just before the caret, if any.
    pub fn char_before_caret(&self) -> Option<char> {
        let at = self.caret_offset();
        let buf = self.ed.buffer();
        let line_start = buf.line_start(buf.line_of(at));
        buf.slice(line_start, at).chars().next_back()
    }

    /// Open the completion list over `popup`; `None` closes it.
    pub fn show_completion(&mut self, popup: Option<Popup>) {
        self.completion = popup.filter(|p| !p.is_empty());
    }

    /// After typing, the list follows the word: filtered by what is
    /// typed since its anchor, or closed when the caret left the word.
    /// Whether it is still open.
    pub fn refilter_completion(&mut self) -> bool {
        let at = self.caret_offset();
        let Some(anchor) = self.completion.as_ref().map(|p| p.anchor) else {
            return false;
        };
        let typed = (at >= anchor && self.cursors() == 1)
            .then(|| self.slice(anchor, at))
            .filter(|t| t.chars().all(|c| c.is_alphanumeric() || c == '_'));
        match typed {
            Some(q) => {
                if let Some(p) = self.completion.as_mut() {
                    p.filter(&q);
                }
                if self.completion.as_ref().is_some_and(Popup::is_empty) {
                    self.completion = None;
                }
            }
            None => self.completion = None,
        }
        self.completion.is_some()
    }

    /// Insert a completion: bytes `from` to the caret (and `tail` bytes
    /// after it) become `insert` (a snippet when `snippet`), and `extra`
    /// edits elsewhere (an import) go in with it, as one undo step. A
    /// snippet's first tab stop is selected (a cursor at each place it
    /// appears); Tab goes on to the next.
    pub fn complete(
        &mut self,
        from: usize,
        tail: usize,
        insert: &str,
        snippet: bool,
        extra: Vec<Change>,
        now_ms: u64,
    ) -> Step {
        self.completion = None;
        self.snippet = None;
        let buf = self.ed.buffer();
        let at = self.caret_offset();
        let line = buf.line_of(at);
        let from = buf.clamp(from.min(at)).max(buf.line_start(line));
        let to = buf.clamp((at + tail).min(buf.line_end(line)));
        // Lines after the first keep the caret line's indent.
        let ls = buf.line_start(line);
        let indent: String = buf
            .slice(ls, buf.line_end(line))
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let src = insert.replace('\n', &format!("\n{indent}"));
        let parsed = if snippet {
            snippet::parse(&src)
        } else {
            snippet::Snippet {
                text: src,
                stops: Vec::new(),
            }
        };
        let mut changes: Vec<Change> = extra
            .into_iter()
            .filter(|c| c.to <= from || c.from >= to)
            .collect();
        changes.push(Change::new(from, to, parsed.text.clone()));
        self.input.caret_moved();
        let before = self.ed.selections().clone();
        let mut start = from;
        let edits = self
            .ed
            .edit(
                changes,
                crate::engine::EditKind::Other,
                now_ms,
                |cs, buf| {
                    start = cs.map_pos(from, Assoc::Before);
                    before.map(cs, buf)
                },
            )
            .unwrap_or_default();
        let stops: Vec<Vec<(usize, usize)>> = parsed
            .stops
            .iter()
            .map(|ranges| {
                ranges
                    .iter()
                    .map(|r| (start + r.start, start + r.end))
                    .collect()
            })
            .collect();
        let first = stops
            .first()
            .cloned()
            .unwrap_or_else(|| vec![(start + parsed.text.len(), start + parsed.text.len())]);
        self.ed.set_selections(
            first.iter().map(|&(a, b)| Selection::new(a, b)).collect(),
            0,
        );
        let step = self.sync(Step {
            edits,
            reveal: true,
            handled: true,
            ..Step::default()
        });
        if stops.len() > 1 {
            self.snippet = Some(SnippetSession { stops, at: 0 });
        }
        step
    }

    /// Go to the next (or previous) tab stop of the snippet being filled
    /// in. False when there is none.
    fn snippet_step(&mut self, forward: bool) -> bool {
        let Some(sn) = self.snippet.as_mut() else {
            return false;
        };
        let next = if forward {
            sn.at + 1
        } else if sn.at == 0 {
            return true;
        } else {
            sn.at - 1
        };
        let Some(ranges) = sn.stops.get(next).cloned() else {
            self.snippet = None;
            return false;
        };
        sn.at = next;
        if next + 1 == sn.stops.len() {
            self.snippet = None;
        }
        self.input.caret_moved();
        self.ed.set_selections(
            ranges.iter().map(|&(a, b)| Selection::new(a, b)).collect(),
            0,
        );
        true
    }

    /// Move the caret to the next (or previous) problem, wrapping around.
    /// Whether there was one.
    pub fn next_problem(&mut self, back: bool) -> bool {
        let at = self.caret_offset();
        let starts: Vec<usize> = self.problems.iter().map(|p| p.0).collect();
        let target = if back {
            starts
                .iter()
                .rev()
                .find(|&&s| s < at)
                .or(starts.last())
                .copied()
        } else {
            starts.iter().find(|&&s| s > at).or(starts.first()).copied()
        };
        let Some(t) = target else { return false };
        self.input.caret_moved();
        self.ed.set_selections(vec![Selection::caret(t)], 0);
        true
    }

    /// Where the primary caret is, in pixels from the top of the text, to
    /// scroll it into view.
    pub fn caret_top(&self) -> f64 {
        self.caret().0 as f64 * LINE_PX
    }

    /// After a command: the textarea mirrors the selected text (so the
    /// webview's own copy and cut work), or takes typing at the caret.
    fn sync(&mut self, mut step: Step) -> Step {
        if let Some(sn) = self.snippet.as_mut() {
            for cs in &step.edits {
                for ranges in &mut sn.stops {
                    for r in ranges.iter_mut() {
                        *r = (
                            cs.map_pos(r.0, Assoc::Before),
                            cs.map_pos(r.1, Assoc::After),
                        );
                    }
                }
            }
        }
        let sels = self.ed.selections().as_slice();
        let selected = sels.iter().any(|s| !s.is_empty()).then(|| {
            let buf = self.ed.buffer();
            sels.iter()
                .map(|s| buf.slice(s.from(), s.to()))
                .collect::<Vec<_>>()
                .join("\n")
        });
        step.reset = self.input.want(selected.as_deref());
        self.refind();
        step
    }

    fn run(&mut self, cmd: Command, now_ms: u64) -> Edits {
        let moves = matches!(
            cmd,
            Command::Move { .. }
                | Command::Click { .. }
                | Command::Drag { .. }
                | Command::AddCursor { .. }
                | Command::SelectNext
                | Command::SelectAllMatches
                | Command::SelectAll
                | Command::SelectLine
                | Command::Collapse
                | Command::ExpandSelection
                | Command::ShrinkSelection
                | Command::MatchBracket
        );
        if moves {
            self.input.caret_moved();
        }
        self.ed.run(cmd, now_ms)
    }

    /// A key down in the textarea. Keys the editor does not take (letters,
    /// the app's shortcuts) are left alone: typing then arrives as input.
    pub fn key(&mut self, k: &KeyPress, composing: bool, now_ms: u64) -> Step {
        if composing || self.input.composing() {
            return Step::default();
        }
        let plain = !k.mod_key && !k.alt;
        let handled = Step {
            handled: true,
            ..Step::default()
        };
        if self.completion.is_some() && plain {
            match k.key.as_str() {
                "ArrowDown" | "ArrowUp" | "PageDown" | "PageUp" if !k.shift => {
                    let by = match k.key.as_str() {
                        "ArrowDown" => 1,
                        "ArrowUp" => -1,
                        "PageDown" => 8,
                        _ => -8,
                    };
                    if let Some(p) = self.completion.as_mut() {
                        p.move_by(by);
                    }
                    return handled;
                }
                "Enter" | "Tab" if !k.shift => {
                    return Step {
                        ui: Some(Action::Accept),
                        ..handled
                    };
                }
                "Escape" => {
                    self.completion = None;
                    return handled;
                }
                "ArrowLeft" | "ArrowRight" | "Home" | "End" => self.completion = None,
                _ => {}
            }
        }
        if self.snippet.is_some() && plain && k.key == "Tab" {
            if self.snippet_step(!k.shift) {
                return self.sync(Step {
                    reveal: true,
                    ..handled
                });
            }
        } else if self.snippet.is_some() && plain && k.key == "Escape" {
            self.snippet = None;
        }
        // Ctrl+K, then Ctrl+I: what is under the caret.
        if std::mem::take(&mut self.chord) && k.mod_key && k.key.eq_ignore_ascii_case("i") {
            return Step {
                ui: Some(Action::Hover),
                ..handled
            };
        }
        if k.mod_key && !k.alt && !k.shift && k.key.eq_ignore_ascii_case("k") {
            self.chord = true;
            return handled;
        }
        if k.key == "Escape" && !k.mod_key && !k.alt {
            if self.find.is_some() {
                self.find = None;
                return self.sync(Step {
                    handled: true,
                    ..Step::default()
                });
            }
            if self.cursors() > 1 || !self.ed.selections().primary().is_empty() {
                let edits = self.run(Command::Collapse, now_ms);
                return self.sync(Step {
                    edits,
                    handled: true,
                    ..Step::default()
                });
            }
            return Step::default();
        }
        let Some(action) = action_for(k) else {
            return Step::default();
        };
        let mut step = Step {
            handled: true,
            reveal: true,
            ..Step::default()
        };
        match action {
            Action::Run(cmd) => step.edits = self.run(cmd, now_ms),
            Action::Undo => step.edits = self.ed.undo(),
            Action::Redo => step.edits = self.ed.redo(),
            Action::FindNext { back } => self.find_step(!back),
            Action::NextProblem { back } => {
                if self.next_problem(back) {
                    step.ui = Some(Action::NextProblem { back });
                }
            }
            other => {
                if let Action::Find { replace } = other {
                    self.open_find(replace);
                }
                step.ui = Some(other);
                step.reveal = false;
            }
        }
        self.sync(step)
    }

    /// The textarea's `input` event: it holds `value` now.
    pub fn input(&mut self, value: &str, now_ms: u64) -> Step {
        let effect = self.input.on_input(value);
        self.effect(effect, now_ms)
    }

    fn effect(&mut self, effect: Effect, now_ms: u64) -> Step {
        let edits = match effect {
            Effect::None => Vec::new(),
            Effect::Replace(text) => self.ed.run(Command::Insert(text), now_ms),
            Effect::Edit { delete: 0, insert } => self.ed.run(Command::Insert(insert), now_ms),
            Effect::Edit { delete, insert } => self
                .ed
                .run(Command::ReplaceBefore { delete, insert }, now_ms),
        };
        let reveal = !edits.is_empty();
        self.sync(Step {
            edits,
            reveal,
            ..Step::default()
        })
    }

    /// `compositionstart`.
    pub fn composition_start(&mut self) {
        self.input.on_composition_start();
    }

    /// `compositionupdate`.
    pub fn composition_update(&mut self, data: &str) {
        self.input.on_composition_update(data);
    }

    /// `compositionend`: the committed text goes in.
    pub fn composition_end(&mut self, data: &str, now_ms: u64) -> Step {
        let effect = self.input.on_composition_end(data);
        self.effect(effect, now_ms)
    }

    /// The page's answer to a reset: `ack:<gen>` or `nack:<gen>:<value>`.
    pub fn answer(&mut self, report: &str, now_ms: u64) -> Step {
        let mut parts = report.splitn(3, ':');
        let (kind, gen_) = (parts.next(), parts.next().and_then(|g| g.parse().ok()));
        match (kind, gen_) {
            (Some("ack"), Some(g)) => {
                self.input.on_ack(g);
                Step::default()
            }
            (Some("nack"), Some(g)) => {
                let value = parts.next().unwrap_or("");
                let effect = self.input.on_nack(g, value);
                self.effect(effect, now_ms)
            }
            _ => Step::default(),
        }
    }

    /// The textarea was drawn again: it is empty now.
    pub fn restart_input(&mut self) {
        self.input.restart();
    }

    /// The byte offset of a place the page reported: line `line`, the
    /// segment starting at byte `at` of it, `units` UTF-16 units in; or
    /// the line's end when `at` is `None`.
    pub fn offset(&self, line: usize, at: Option<usize>, units: usize) -> usize {
        let buf = self.ed.buffer();
        let line = line.min(buf.line_count().saturating_sub(1));
        let (start, end) = (buf.line_start(line), buf.line_end(line));
        match at {
            None => end,
            Some(at) => {
                let from = buf.floor(start + at.min(end - start));
                let rest = buf.slice(from, end);
                buf.clamp(from + crate::utf16_to_byte(&rest, units))
            }
        }
    }

    /// A click at byte `at`: `count` 2 selects a word, 3 a line; Shift
    /// extends, Alt adds a cursor.
    pub fn click(&mut self, at: usize, count: u8, shift: bool, alt: bool, now_ms: u64) -> Step {
        let how = if alt {
            Click::Add
        } else if shift {
            Click::Extend
        } else {
            Click::Set
        };
        let edits = self.run(Command::Click { at, how, count }, now_ms);
        self.sync(Step {
            edits,
            ..Step::default()
        })
    }

    /// A drag from the last click to byte `at`.
    pub fn drag(&mut self, at: usize, now_ms: u64) -> Step {
        let edits = self.run(Command::Drag { at }, now_ms);
        self.sync(Step {
            edits,
            ..Step::default()
        })
    }

    /// The file changed on disk to `text`: follow it, cursors kept.
    pub fn reload(&mut self, text: &str, now_ms: u64) -> Step {
        let edits = self.ed.reload(text, now_ms);
        self.sync(Step {
            edits,
            ..Step::default()
        })
    }

    /// Replace the text with a change made elsewhere (a formatter, a
    /// rename): one undo step.
    pub fn apply(&mut self, changes: Vec<Change>, now_ms: u64) -> Step {
        let before = self.ed.selections().clone();
        let edits = self
            .ed
            .edit(
                changes,
                crate::engine::EditKind::Other,
                now_ms,
                |cs, buf| before.map(cs, buf),
            )
            .unwrap_or_default();
        self.sync(Step {
            edits,
            ..Step::default()
        })
    }

    /// The caret to 1-based `line`, `column`.
    pub fn go_to(&mut self, line: usize, column: usize) -> Step {
        self.input.caret_moved();
        self.ed.go_to_line(line, column);
        self.sync(Step {
            reveal: true,
            ..Step::default()
        })
    }

    /// Select bytes `from..to` (a search result, a definition).
    pub fn select(&mut self, from: usize, to: usize) -> Step {
        self.input.caret_moved();
        let buf = self.ed.buffer();
        let (from, to) = (buf.clamp(from), buf.clamp(to));
        self.ed.set_selections(vec![Selection::new(from, to)], 0);
        self.sync(Step {
            reveal: true,
            ..Step::default()
        })
    }

    // Find and replace.

    fn open_find(&mut self, replace: bool) {
        let p = self.ed.selections().primary();
        let picked = (!p.is_empty()
            && self.ed.buffer().line_of(p.from()) == self.ed.buffer().line_of(p.to()))
        .then(|| self.ed.buffer().slice(p.from(), p.to()));
        let f = self.find.get_or_insert_with(FindState::default);
        f.replacing = replace;
        if let Some(text) = picked {
            f.query.text = text;
        }
    }

    /// Search again: the text or the query changed.
    fn refind(&mut self) {
        let Some(f) = self.find.as_mut() else { return };
        match find::find_all(&self.ed.text(), &f.query) {
            Ok(m) => {
                f.matches = m;
                f.error = None;
            }
            Err(e) => {
                f.matches.clear();
                f.error = Some(e);
            }
        }
        let p = self.ed.selections().primary();
        f.current = f
            .matches
            .iter()
            .position(|&(a, b)| a == p.from() && b == p.to());
    }

    /// The find bar's query changed.
    pub fn set_query(&mut self, query: Query) -> Step {
        self.find.get_or_insert_with(FindState::default).query = query;
        self.refind();
        // Show the first match from the caret, as you type.
        let at = self.ed.selections().primary().from();
        let next = self
            .find
            .as_ref()
            .and_then(|f| find::step(&f.matches, at, true));
        match next.and_then(|i| self.find.as_ref().map(|f| f.matches[i])) {
            Some((a, b)) => self.select(a, b),
            None => Step::default(),
        }
    }

    /// The replacement changed.
    pub fn set_replacement(&mut self, with: &str) {
        if let Some(f) = self.find.as_mut() {
            f.replace = with.to_owned();
        }
    }

    /// Go to the next (or previous) match.
    pub fn find_step(&mut self, forward: bool) {
        self.refind();
        let Some(f) = &self.find else { return };
        let p = self.ed.selections().primary();
        let from = if forward { p.to() } else { p.from() };
        if let Some(i) = find::step(&f.matches, from, forward) {
            let (a, b) = f.matches[i];
            self.input.caret_moved();
            self.ed.set_selections(vec![Selection::new(a, b)], 0);
            self.refind();
        }
    }

    /// A cursor on every match.
    pub fn select_matches(&mut self) -> Step {
        let Some(f) = &self.find else {
            return Step::default();
        };
        if f.matches.is_empty() {
            return Step::default();
        }
        let all = f
            .matches
            .iter()
            .map(|&(a, b)| Selection::new(a, b))
            .collect();
        self.input.caret_moved();
        self.ed.set_selections(all, 0);
        self.sync(Step::default())
    }

    /// Replace the current match and go to the next.
    pub fn replace_one(&mut self, now_ms: u64) -> Step {
        self.refind();
        let Some(f) = self.find.clone() else {
            return Step::default();
        };
        let Some(i) = f.current else {
            self.find_step(true);
            return self.sync(Step::default());
        };
        let (a, b) = f.matches[i];
        let text = self.ed.text();
        let insert = find::replace_all(&text[a..b], &f.query, &f.replace)
            .ok()
            .and_then(|c| c.into_iter().next())
            .map_or_else(|| f.replace.clone(), |c| c.insert);
        let step = self.apply(vec![Change::new(a, b, insert)], now_ms);
        self.find_step(true);
        Step {
            reset: self.sync(Step::default()).reset.or(step.reset),
            ..step
        }
    }

    /// Replace every match, as one undo step.
    pub fn replace_all(&mut self, now_ms: u64) -> Step {
        let Some(f) = self.find.clone() else {
            return Step::default();
        };
        match find::replace_all(&self.ed.text(), &f.query, &f.replace) {
            Ok(changes) if !changes.is_empty() => self.apply(changes, now_ms),
            _ => Step::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(e: &mut CodeEditor, chord: &str) -> Step {
        e.key(&KeyPress::parse(chord), false, 0)
    }

    #[test]
    fn keys_map_like_vs_code() {
        let a = |c: &str| action_for(&KeyPress::parse(c));
        assert_eq!(a("Mod+d"), Some(Action::Run(Command::SelectNext)));
        assert_eq!(
            a("Mod+Shift+L"),
            Some(Action::Run(Command::SelectAllMatches))
        );
        assert_eq!(
            a("Alt+ArrowUp"),
            Some(Action::Run(Command::MoveLines { up: true }))
        );
        assert_eq!(
            a("Mod+Alt+ArrowDown"),
            Some(Action::Run(Command::AddCursor { above: false }))
        );
        assert_eq!(a("Mod+/"), Some(Action::Run(Command::ToggleComment)));
        assert_eq!(a("Mod+Shift+Z"), Some(Action::Redo));
        assert_eq!(a("Mod+f"), Some(Action::Find { replace: false }));
        assert_eq!(a("x"), None, "letters are typing");
        assert_eq!(a("Mod+p"), None, "the app's own shortcut");
    }

    #[test]
    fn typing_goes_through_the_textarea() {
        let mut e = CodeEditor::new("a.rs", "");
        let step = e.input("f", 0);
        assert_eq!(step.edits.len(), 1);
        let _ = e.input("fn", 0);
        assert_eq!(e.text(), "fn");
        // A bracket typed closes itself.
        let _ = e.input("fn(", 0);
        assert_eq!(e.text(), "fn()");
        let _ = press(&mut e, "Enter");
        assert_eq!(e.text(), "fn(\n    \n)");
    }

    #[test]
    fn a_selection_is_mirrored_for_copy_and_cut() {
        let mut e = CodeEditor::new("a.rs", "let x = 1;\n");
        let step = press(&mut e, "Mod+d");
        let reset = step.reset.expect("the textarea mirrors the word");
        assert!(reset.select_all);
        assert_eq!(reset.value, "let");
        let _ = e.answer(&format!("ack:{}", reset.generation), 0);
        // Cut: the textarea empties.
        let _ = e.input("", 0);
        assert_eq!(e.text(), " x = 1;\n");
    }

    #[test]
    fn input_methods_commit_once() {
        let mut e = CodeEditor::new("a.txt", "");
        e.composition_start();
        e.composition_update("vie");
        assert_eq!(e.input("vie", 0).edits.len(), 0, "nothing while composing");
        assert_eq!(e.preedit(), "vie");
        let _ = e.composition_end("việt", 0);
        assert_eq!(e.text(), "việt");
    }

    #[test]
    fn clicks_map_page_positions_to_offsets() {
        let mut e = CodeEditor::new("a.rs", "ab\ncdé f\n");
        // Line 1, the segment at byte 0, 3 UTF-16 units in: after "cdé".
        let at = e.offset(1, Some(0), 3);
        assert_eq!(at, 3 + "cdé".len());
        assert_eq!(e.offset(0, None, 0), 2, "past the end: the line's end");
        let _ = e.click(at, 1, false, false, 0);
        assert_eq!(e.caret(), (1, 3));
        let _ = e.click(0, 1, false, true, 0);
        assert_eq!(e.cursors(), 2, "Alt+click adds a cursor");
    }

    #[test]
    fn find_selects_steps_and_replaces() {
        let mut e = CodeEditor::new("a.rs", "foo bar foo baz foo\n");
        let step = press(&mut e, "Mod+f");
        assert_eq!(step.ui, Some(Action::Find { replace: false }));
        let _ = e.set_query(Query::plain("foo"));
        let f = e.find.as_ref().unwrap();
        assert_eq!(f.matches.len(), 3);
        assert_eq!(f.current, Some(0));
        e.find_step(true);
        assert_eq!(e.find.as_ref().unwrap().current, Some(1));
        e.set_replacement("qux");
        let _ = e.replace_all(0);
        assert_eq!(e.text(), "qux bar qux baz qux\n");
        let _ = e.editor();
        let _ = press(&mut e, "Mod+z");
        assert_eq!(e.text(), "foo bar foo baz foo\n", "one undo step");
        let _ = press(&mut e, "Escape");
        assert!(e.find.is_none(), "Esc closes the find bar first");
    }

    #[test]
    fn the_window_follows_the_scroll() {
        let text: String = (0..1000).map(|i| format!("line {i}\n")).collect();
        let mut e = CodeEditor::new("a.txt", &text);
        assert!(!e.scrolled(0.0, 400.0), "the first lines are drawn already");
        assert!(
            !e.scrolled(LINE_PX * 5.0, 400.0),
            "a small scroll draws nothing new"
        );
        assert!(e.scrolled(LINE_PX * 500.0, 400.0));
        let chunks = e.view();
        let drawn: usize = chunks
            .iter()
            .filter(|c| !c.is_placeholder())
            .map(|c| c.len)
            .sum();
        assert!(drawn < 300, "only lines near the view are drawn: {drawn}");
        assert_eq!(chunks.iter().map(|c| c.len).sum::<usize>(), 1001);
    }

    #[test]
    fn language_server_keys_ask_the_host() {
        let mut e = CodeEditor::new("a.rs", "fn a() {}\n");
        assert_eq!(press(&mut e, "F12").ui, Some(Action::Definition));
        assert_eq!(press(&mut e, "Shift+F12").ui, Some(Action::References));
        assert_eq!(press(&mut e, "F2").ui, Some(Action::Rename));
        assert_eq!(press(&mut e, "Shift+Alt+F").ui, Some(Action::Format));
        assert_eq!(press(&mut e, "Mod+.").ui, Some(Action::CodeActions));
        assert_eq!(press(&mut e, "Mod+ ").ui, Some(Action::Complete));
        // The chord: Ctrl+K, then Ctrl+I.
        let first = press(&mut e, "Mod+k");
        assert!(first.handled && first.ui.is_none());
        assert_eq!(press(&mut e, "Mod+i").ui, Some(Action::Hover));
        assert_eq!(press(&mut e, "Mod+i").ui, None, "only right after Ctrl+K");
    }

    #[test]
    fn a_snippet_completion_selects_its_stops_in_turn() {
        let text = "fn main() {\n    pri\n}\n";
        let mut e = CodeEditor::new("a.rs", text);
        let at = text.find("pri").unwrap() + 3;
        let _ = e.click(at, 1, false, false, 0);
        e.show_completion(Some(Popup::new(
            vec![crate::complete::Item {
                label: "println!".into(),
                filter: "println!".into(),
                ..Default::default()
            }],
            at - 3,
            "pri",
        )));
        assert_eq!(press(&mut e, "Enter").ui, Some(Action::Accept));
        let _ = e.complete(
            at - 3,
            0,
            "println!(\"${1:text}\", ${2:x})$0",
            true,
            vec![Change::new(0, 0, "use std::fmt;\n")],
            0,
        );
        assert_eq!(
            e.text(),
            "use std::fmt;\nfn main() {\n    println!(\"text\", x)\n}\n"
        );
        assert!(e.completion.is_none());
        let (a, b) = e.selection();
        assert_eq!(e.slice(a, b), "text");
        // Typing replaces the stop; Tab goes on to the next, then the end.
        let _ = e.input("hi", 0);
        let _ = press(&mut e, "Tab");
        let (a, b) = e.selection();
        assert_eq!(e.slice(a, b), "x");
        let _ = press(&mut e, "Tab");
        assert_eq!(e.slice(e.caret_offset() - 1, e.caret_offset()), ")");
        assert!(e.text().contains("println!(\"hi\", x)"));
        let _ = press(&mut e, "Mod+z");
        let _ = press(&mut e, "Mod+z");
        assert_eq!(e.text(), text, "the import and the insert undo together");
    }

    #[test]
    fn the_list_follows_typing_and_keys() {
        let mut e = CodeEditor::new("a.rs", "x.");
        let _ = e.click(2, 1, false, false, 0);
        let items = ["len", "last", "push"]
            .map(|l| crate::complete::Item {
                label: l.into(),
                filter: l.into(),
                sort: l.into(),
                ..Default::default()
            })
            .to_vec();
        e.show_completion(Some(Popup::new(items, 2, "")));
        let _ = press(&mut e, "ArrowDown");
        assert_eq!(e.completion.as_ref().unwrap().selected_row(), 1);
        let _ = e.input("l", 0);
        assert!(e.refilter_completion());
        assert_eq!(e.completion.as_ref().unwrap().query, "l");
        let _ = e.input("l(", 0);
        assert!(!e.refilter_completion(), "a non-word character closes it");
    }

    #[test]
    fn problems_are_marked_and_visited() {
        let text = "let a = 1;\nlet b = bad;\nlet c = bad;\n";
        let mut e = CodeEditor::new("a.rs", text);
        let one = text.find("bad").unwrap();
        let two = text.rfind("bad").unwrap();
        e.set_problems(vec![(one, one + 3, Mark::Error), (two, two, Mark::Warning)]);
        let chunks = e.view();
        let lines: Vec<&display::Line> = chunks.iter().flat_map(|c| c.lines.iter()).collect();
        assert_eq!(lines[0].mark, None);
        assert_eq!(lines[1].mark, Some(Mark::Error));
        let marked: String = lines[1]
            .segs
            .iter()
            .filter(|s| s.mark == Some(Mark::Error))
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(marked, "bad");
        let warned: String = lines[2]
            .segs
            .iter()
            .filter(|s| s.mark.is_some())
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(warned, "b", "no width: the character after");
        assert_eq!(
            press(&mut e, "F8").ui,
            Some(Action::NextProblem { back: false })
        );
        assert_eq!(e.caret_offset(), one);
        let _ = press(&mut e, "F8");
        assert_eq!(e.caret_offset(), two);
        let _ = press(&mut e, "F8");
        assert_eq!(e.caret_offset(), one, "wraps around");
        let _ = press(&mut e, "Shift+F8");
        assert_eq!(e.caret_offset(), two);
    }
}
