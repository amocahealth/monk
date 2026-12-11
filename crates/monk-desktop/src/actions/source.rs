//! Source mode: the plain textarea, run by `monk_editor::source::Source`
//! (undo, redo and Vim on the editor engine).

use dioxus::prelude::*;
use monk_editor::byte_to_utf16;
use monk_editor::source::{Outcome, Source};
use monk_editor::vim::{Key as VimKey, Mode as VimMode};

use crate::bridge;
use crate::session::Session;
use crate::state::{Ui, View};

use super::{end_edit, schedule_save};

/// Turn whole-note source mode on or off. Vim starts over in Normal
/// mode at the top.
pub(crate) fn toggle_source(mut ui: Ui) {
    if ui.note().is_none() {
        return;
    }
    end_edit(ui);
    let on = !*ui.source.peek();
    ui.source.set(on);
    ui.source_gen.with_mut(|g| *g += 1);
    ui.source_doc.set(None);
}

/// Milliseconds since the app started: the clock undo groups typing by.
pub(crate) fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(std::time::Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Run `f` on source mode's model of the open note, made first if there
/// is none or it holds another note or other text (the note was switched
/// or reloaded): it never drifts from what is shown.
fn with_source<R>(s: &Session, mut ui: Ui, f: impl FnOnce(&mut Source) -> R) -> Option<R> {
    let note = ui.note()?;
    let mut slot = ui.source_doc.write();
    let stale = slot
        .as_ref()
        .is_none_or(|(path, src)| *path != note.path || !src.holds(&note.text));
    if stale {
        let vim = s.app.config().app.vim;
        *slot = Some((note.path.clone(), Source::new(&note.text, vim)));
    }
    slot.as_mut().map(|(_, src)| f(src))
}

/// Apply source-mode edits to the open note's text and schedule a save.
fn apply_source_edits(s: &Session, mut ui: Ui, edits: &monk_editor::engine::Edits) -> bool {
    if edits.is_empty() {
        return false;
    }
    {
        let mut view = ui.view.write();
        let View::Note(note) = &mut *view else {
            return false;
        };
        note.text = monk_editor::engine::apply_edits(&note.text, edits);
    }
    schedule_save(s, ui);
    true
}

/// Show an outcome: the note's text follows, the textarea gets the
/// change written into it (its `input` event then finds the text already
/// up to date), and the caret or selection goes where it says.
fn show_outcome(s: &Session, ui: Ui, out: Outcome) {
    let Some(old) = ui.note().map(|n| n.text) else {
        return;
    };
    apply_source_edits(s, ui, &out.edits);
    let Some(new) = ui.note().map(|n| n.text) else {
        return;
    };
    let (from, to) = out.select;
    if let Some(c) = &out.write {
        bridge::replace_in_editor(
            byte_to_utf16(&old, c.from),
            byte_to_utf16(&old, c.to),
            &c.insert,
            byte_to_utf16(&new, to),
        );
    }
    bridge::select_in_editor(byte_to_utf16(&new, from), byte_to_utf16(&new, to));
}

/// The source textarea was put on the page: focus is there; select what
/// the model says (Vim's block caret).
pub(crate) fn source_mounted(s: &Session, ui: Ui) {
    bridge::watch_caret();
    let Some((from, to)) = with_source(s, ui, |src| src.selection()) else {
        return;
    };
    let Some(text) = ui.note().map(|n| n.text) else {
        return;
    };
    bridge::select_in_editor(byte_to_utf16(&text, from), byte_to_utf16(&text, to));
}

/// The source textarea changed (typing, a paste, or a change Rust wrote
/// into it): the model and the note's text follow.
pub(crate) fn source_input(s: &Session, ui: Ui, value: &str) {
    let now = now_ms();
    if let Some(edits) = with_source(s, ui, |src| src.typed(value, now)) {
        apply_source_edits(s, ui, &edits);
    }
}

/// A caret report from the page (`m:12` after a click, `k:12` after an
/// arrow key; UTF-16 units). In Normal and Visual mode Vim owns the caret,
/// so only clicks move it there.
pub(crate) fn caret_report(s: &Session, ui: Ui, report: &str) {
    let Some((how, at)) = report.split_once(':') else {
        return;
    };
    let Ok(units) = at.parse::<usize>() else {
        return;
    };
    with_source(s, ui, |src| {
        let at = monk_editor::utf16_to_byte(&src.text(), units);
        src.caret_moved(at, how == "m");
    });
}

/// A key in the source textarea. `Mod+Z` undoes and `Mod+Shift+Z` or
/// `Mod+Y` redoes, from the model's history (the webview's own would not
/// survive the textarea being drawn again). With Vim on, keys Vim takes
/// are kept from the textarea; in Insert mode everything but Esc passes.
pub(crate) fn source_key(s: &Session, ui: Ui, e: &KeyboardEvent) {
    let m = e.modifiers();
    if m.ctrl() || m.meta() {
        let Key::Character(c) = e.key() else { return };
        let out = match (c.to_lowercase().as_str(), m.shift()) {
            ("z", false) => with_source(s, ui, Source::undo),
            ("z", true) | ("y", false) => with_source(s, ui, Source::redo),
            _ => return,
        };
        e.prevent_default();
        if let Some(out) = out {
            show_outcome(s, ui, out);
        }
        return;
    }
    if m.alt() {
        return;
    }
    let Some(mode) = with_source(s, ui, |src| src.vim_mode()).flatten() else {
        return;
    };
    let normal = mode != VimMode::Insert;
    let key = match e.key() {
        Key::Character(c) if c.chars().count() == 1 => {
            VimKey::Char(c.chars().next().unwrap_or(' '))
        }
        Key::Escape => VimKey::Esc,
        Key::Enter => VimKey::Enter,
        Key::Backspace => VimKey::Backspace,
        Key::ArrowLeft if normal => VimKey::Char('h'),
        Key::ArrowRight if normal => VimKey::Char('l'),
        Key::ArrowUp if normal => VimKey::Char('k'),
        Key::ArrowDown if normal => VimKey::Char('j'),
        _ => return,
    };
    let now = now_ms();
    match with_source(s, ui, |src| src.key(key, now)) {
        Some(Ok(Some(out))) => {
            e.prevent_default();
            show_outcome(s, ui, out);
        }
        Some(Ok(None)) | None => {}
        Some(Err(err)) => {
            e.prevent_default();
            ui.error(format!("Vim could not make that change: {err}"));
        }
    }
}
