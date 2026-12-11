//! The code view's events, forwarded to `monk_editor::code::CodeEditor`:
//! keys, typing through the hidden textarea, input methods, clicks and
//! drags, scrolling, and the find and go-to bars. Each step's edits go to
//! the open file's text (saved like a note: hash-checked, with history),
//! and what to draw is taken from the model afterwards.

use dioxus::prelude::*;
use monk_editor::code::{CodeEditor, KeyPress, Step};
use monk_editor::find::Query;

use crate::bridge;
use crate::session::Session;
use crate::state::{CodeBar, Ui, View};

use super::schedule_save;
use super::source::now_ms;

/// Run `f` on the model of the open code file, made first if there is
/// none or it holds another file. If the file's text changed under it (a
/// reload from disk), the model follows with the cursors kept.
fn with_code<R>(mut ui: Ui, f: impl FnOnce(&mut CodeEditor) -> R) -> Option<R> {
    let doc = ui.note().filter(|n| n.is_code())?;
    let mut slot = ui.code.write();
    let other = slot.as_ref().is_none_or(|(path, _)| *path != doc.path);
    if other {
        *slot = Some((doc.path.clone(), CodeEditor::new(&doc.path, &doc.text)));
    }
    let (_, code) = slot.as_mut()?;
    if !code.holds(&doc.text) {
        let _ = code.reload(&doc.text, now_ms());
        code.restart_input();
    }
    Some(f(code))
}

/// Draw the model again: chunks and the caret's place.
fn redraw(mut ui: Ui) {
    let drawn = with_code(ui, |c| {
        let (line, col) = c.caret();
        (c.view(), (line, col, c.cursors()))
    });
    if let Some((chunks, caret)) = drawn {
        ui.code_chunks.set(chunks);
        ui.code_caret.set(caret);
    }
}

/// Act on a step: its edits go to the file's text (and a save is
/// scheduled), its reset to the page, and the view is drawn again.
fn finish(s: &Session, mut ui: Ui, step: Step) {
    if !step.edits.is_empty() {
        {
            let mut view = ui.view.write();
            if let View::Note(doc) = &mut *view {
                doc.text = monk_editor::engine::apply_edits(&doc.text, &step.edits);
            }
        }
        schedule_save(s, ui);
    }
    if let Some(r) = &step.reset {
        bridge::code_reset(r.generation, &r.expect, &r.value, r.select_all);
    }
    redraw(ui);
    if step.reveal
        && let Some(top) = with_code(ui, |c| c.caret_top())
    {
        bridge::code_reveal(top, false);
    }
}

/// A code file was shown (opened, or reloaded from disk): build what to
/// draw before the view is on the page.
pub(crate) fn opened(ui: Ui) {
    redraw(ui);
}

/// The code view was put on the page (or another file shown in it).
pub(crate) fn mounted(ui: Ui) {
    bridge::watch_code();
    with_code(ui, CodeEditor::restart_input);
    redraw(ui);
    if let Some(top) = with_code(ui, |c| c.caret_top()) {
        bridge::code_reveal(top, true);
    }
}

/// A key down in the hidden textarea. The editor's keys are kept from
/// the page and from the app's shortcuts; others (letters, `Mod+P`) pass.
pub(crate) fn key(s: &Session, mut ui: Ui, e: &KeyboardEvent) {
    let m = e.modifiers();
    let press = KeyPress {
        key: match e.key() {
            Key::Character(c) => c,
            other => other.to_string(),
        },
        mod_key: m.ctrl() || m.meta(),
        shift: m.shift(),
        alt: m.alt(),
    };
    let Some(step) = with_code(ui, |c| c.key(&press, e.is_composing(), now_ms())) else {
        return;
    };
    if step.handled {
        e.prevent_default();
        e.stop_propagation();
    }
    match &step.ui {
        Some(monk_editor::code::Action::Find { .. }) => ui.code_bar.set(Some(CodeBar::Find)),
        Some(monk_editor::code::Action::GoToLine) => ui.code_bar.set(Some(CodeBar::GoTo)),
        _ => {}
    }
    if press.key == "Escape" && step.handled {
        ui.code_bar.set(None);
    }
    finish(s, ui, step);
}

/// The hidden textarea's `input`: typing, a paste or a cut.
pub(crate) fn input(s: &Session, ui: Ui, value: &str) {
    if let Some(step) = with_code(ui, |c| c.input(value, now_ms())) {
        finish(s, ui, step);
    }
}

/// `compositionstart` and `compositionupdate`: the preedit is drawn.
pub(crate) fn composing(ui: Ui, data: Option<&str>) {
    with_code(ui, |c| match data {
        None => c.composition_start(),
        Some(d) => c.composition_update(d),
    });
    redraw(ui);
}

/// `compositionend`: the committed text goes in.
pub(crate) fn composed(s: &Session, ui: Ui, data: &str) {
    if let Some(step) = with_code(ui, |c| c.composition_end(data, now_ms())) {
        finish(s, ui, step);
    }
}

/// A report from the page: a reset's answer, a click or a drag.
pub(crate) fn report(s: &Session, ui: Ui, value: &str) {
    let now = now_ms();
    let step = with_code(ui, |c| {
        if value.starts_with("ack:") || value.starts_with("nack:") {
            return c.answer(value, now);
        }
        let parts: Vec<&str> = value.split(':').collect();
        let place = |c: &CodeEditor| -> Option<usize> {
            let line = parts.get(1)?.parse().ok()?;
            let at = match *parts.get(2)? {
                "e" => None,
                n => Some(n.parse().ok()?),
            };
            let units = parts.get(3)?.parse().ok()?;
            Some(c.offset(line, at, units))
        };
        match parts.first() {
            Some(&"c") => {
                let Some(at) = place(c) else {
                    return Step::default();
                };
                let count = parts.get(4).and_then(|n| n.parse().ok()).unwrap_or(1u8);
                let flag = |i: usize| parts.get(i) == Some(&"1");
                c.click(at, count.clamp(1, 3), flag(5), flag(6), now)
            }
            Some(&"d") => match place(c) {
                Some(at) => c.drag(at, now),
                None => Step::default(),
            },
            _ => Step::default(),
        }
    });
    if let Some(step) = step {
        finish(s, ui, step);
    }
}

/// The code view scrolled: draw the lines now in view.
pub(crate) fn scrolled(ui: Ui, top: f64, height: f64) {
    if with_code(ui, |c| c.scrolled(top, height)) == Some(true) {
        redraw(ui);
    }
}

// The find bar.

/// The find bar's text or options changed.
pub(crate) fn find_query(s: &Session, ui: Ui, query: Query) {
    if let Some(step) = with_code(ui, |c| c.set_query(query)) {
        finish(s, ui, step);
    }
}

/// The current query, to change one option of it.
pub(crate) fn query(ui: Ui) -> Query {
    with_code(ui, |c| c.find.as_ref().map(|f| f.query.clone()))
        .flatten()
        .unwrap_or_default()
}

/// The replacement text changed.
pub(crate) fn find_replacement(ui: Ui, with: &str) {
    with_code(ui, |c| c.set_replacement(with));
}

/// Next or previous match.
pub(crate) fn find_step(s: &Session, ui: Ui, forward: bool) {
    with_code(ui, |c| c.find_step(forward));
    finish(
        s,
        ui,
        Step {
            reveal: true,
            ..Step::default()
        },
    );
}

/// A cursor on every match, and back to the text.
pub(crate) fn find_select_all(s: &Session, mut ui: Ui) {
    if let Some(step) = with_code(ui, CodeEditor::select_matches) {
        ui.code_bar.set(None);
        finish(s, ui, step);
        focus(ui);
    }
}

/// Replace the current match, or all of them.
pub(crate) fn replace(s: &Session, ui: Ui, all: bool) {
    let now = now_ms();
    let step = with_code(ui, |c| {
        if all {
            c.replace_all(now)
        } else {
            c.replace_one(now)
        }
    });
    if let Some(step) = step {
        finish(s, ui, step);
    }
}

/// Close the bar and go back to the text.
pub(crate) fn close_bar(mut ui: Ui) {
    ui.code_bar.set(None);
    with_code(ui, |c| c.find = None);
    redraw(ui);
    focus(ui);
}

/// "Go to line": `line` or `line:column`.
/// Put the caret of the open code file at `line`:`column` (both from 1)
/// and show it, for a search result.
pub(crate) fn reveal(s: &Session, ui: Ui, line: usize, column: usize) {
    if let Some(step) = with_code(ui, |c| c.go_to(line, column)) {
        finish(s, ui, step);
        focus(ui);
    }
}

pub(crate) fn go_to(s: &Session, mut ui: Ui, target: &str) {
    let mut parts = target.trim().split([':', ',']);
    let Some(line) = parts.next().and_then(|l| l.trim().parse::<usize>().ok()) else {
        return;
    };
    let col = parts
        .next()
        .and_then(|c| c.trim().parse::<usize>().ok())
        .unwrap_or(1);
    if let Some(step) = with_code(ui, |c| c.go_to(line, col)) {
        ui.code_bar.set(None);
        finish(s, ui, step);
        focus(ui);
    }
}

fn focus(ui: Ui) {
    if let Some(top) = with_code(ui, |c| c.caret_top()) {
        bridge::code_reveal(top, true);
    }
}
