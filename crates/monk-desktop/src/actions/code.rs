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

use super::source::now_ms;
use super::{lsp, schedule_save};

/// Run `f` on the model of the open code file, made first if there is
/// none or it holds another file. If the file's text changed under it (a
/// reload from disk), the model follows with the cursors kept.
pub(crate) fn with_code<R>(mut ui: Ui, f: impl FnOnce(&mut CodeEditor) -> R) -> Option<R> {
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

/// Draw the model again: chunks, the caret's place, the list under it.
pub(crate) fn redraw(mut ui: Ui) {
    let drawn = with_code(ui, |c| {
        let (line, col) = c.caret();
        (c.view(), (line, col, c.cursors()))
    });
    if let Some((chunks, caret)) = drawn {
        ui.code_chunks.set(chunks);
        ui.code_caret.set(caret);
    }
    let list = lsp::list_view(ui);
    if *ui.code_list.peek() != list {
        ui.code_list.set(list);
    }
}

/// Act on a step: its edits go to the file's text (and a save is
/// scheduled), its reset to the page, and the view is drawn again.
pub(crate) fn finish(s: &Session, mut ui: Ui, step: Step) {
    if !step.edits.is_empty() {
        let before = {
            let mut view = ui.view.write();
            match &mut *view {
                View::Note(doc) => {
                    let before = doc.text.clone();
                    doc.text = monk_editor::engine::apply_edits(&doc.text, &step.edits);
                    Some((doc.path.clone(), before))
                }
                _ => None,
            }
        };
        if let Some((path, before)) = before {
            lsp::changed(s, &path, &before, &step.edits);
        }
        lsp::hover_off(ui);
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
/// draw before the view is on the page, and tell its language server.
pub(crate) fn opened(s: &Session, mut ui: Ui) {
    ui.code_hover.set(None);
    ui.code_list.set(None);
    if let Some(doc) = ui.note().filter(|n| n.is_code()) {
        lsp::shown(s, ui, &doc.path, &doc.text);
    }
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
    use monk_editor::code::Action as A;
    let ask = step.ui.clone();
    match &ask {
        Some(A::Find { .. }) => ui.code_bar.set(Some(CodeBar::Find)),
        Some(A::GoToLine) => ui.code_bar.set(Some(CodeBar::GoTo)),
        _ => {}
    }
    if press.key == "Escape" {
        lsp::hover_off(ui);
        if step.handled {
            ui.code_bar.set(None);
        }
    }
    let edited = !step.edits.is_empty();
    finish(s, ui, step);
    match ask {
        Some(A::Accept) => lsp::accept(s, ui),
        Some(A::Complete) => lsp::complete(s, ui, None),
        Some(A::Hover | A::NextProblem { .. }) => lsp::hover_caret(s, ui),
        Some(A::Definition) => lsp::definition(s, ui, None),
        Some(A::References) => lsp::references(s, ui),
        Some(A::Rename) => lsp::rename_start(s, ui),
        Some(A::Format) => lsp::format(s, ui),
        Some(A::CodeActions) => lsp::code_actions(s, ui),
        _ if edited => lsp::typed(s, ui, false),
        _ => {}
    }
}

/// The hidden textarea's `input`: typing, a paste or a cut.
pub(crate) fn input(s: &Session, ui: Ui, value: &str) {
    if let Some(step) = with_code(ui, |c| c.input(value, now_ms())) {
        let edited = !step.edits.is_empty();
        finish(s, ui, step);
        if edited {
            lsp::typed(s, ui, true);
        }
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
        lsp::typed(s, ui, true);
    }
}

/// A report from the page: a reset's answer, a click or a drag, or the
/// pointer resting over the text (`h:`) or leaving it (`hx`).
pub(crate) fn report(s: &Session, ui: Ui, value: &str) {
    let now = now_ms();
    if value == "hx" {
        return lsp::hover_off(ui);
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
    if parts.first() == Some(&"h") {
        let found = with_code(ui, |c| {
            let at = place(c)?;
            let line: usize = parts.get(1)?.parse().ok()?;
            let buf = c.editor().buffer();
            let col = buf.slice(buf.line_start(line), at).chars().count();
            Some((at, line, col))
        })
        .flatten();
        if let Some((at, line, col)) = found {
            lsp::hover_at(s, ui, at, line, col);
        }
        return;
    }
    let mut jump = None;
    let step = with_code(ui, |c| {
        if value.starts_with("ack:") || value.starts_with("nack:") {
            return c.answer(value, now);
        }
        match parts.first() {
            Some(&"c") => {
                let Some(at) = place(c) else {
                    return Step::default();
                };
                let count = parts.get(4).and_then(|n| n.parse().ok()).unwrap_or(1u8);
                let flag = |i: usize| parts.get(i) == Some(&"1");
                c.show_completion(None);
                if flag(7) {
                    // Ctrl+click: go to the definition.
                    jump = Some(at);
                }
                c.click(at, count.clamp(1, 3), flag(5), flag(6) && !flag(7), now)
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
    if jump.is_some() || parts.first() == Some(&"c") {
        lsp::hover_off(ui);
    }
    if let Some(at) = jump {
        lsp::definition(s, ui, Some(at));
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
