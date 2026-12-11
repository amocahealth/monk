//! The code view and the language servers (`monk_app::lsp`): the open
//! file's text and edits go to its server; what the server reports comes
//! back through the session's updates; requests (completion, hover,
//! definition, references, rename, formatting, code actions) are asked
//! with the caret's place and answered on the window's loop. An answer to
//! an older request than the latest is dropped.

use std::sync::{Arc, Mutex};

use dioxus::prelude::*;
use monk_app::lsp::{Completion, Severity, Update};
use monk_editor::Change;
use monk_editor::complete::{Item, Popup};
use monk_editor::engine::Edits;
use monk_editor::engine::display::Mark;
use monk_lsp::Splice;

use crate::actions;
use crate::actions::code::{finish, redraw, with_code};
use crate::session::Session;
use crate::state::{CodeBar, CodeHover, CodeList, CodeReview, ListKind, LspView, Modal, Panel, Ui};

use super::source::now_ms;

/// Follow what the servers report, for the life of the window.
pub(crate) fn start(s: &Session, ui: Ui) {
    let Some(mut rx) = s.take_lsp_updates() else {
        return;
    };
    let s = s.clone();
    ui.spawn(async move {
        while let Some(u) = rx.recv().await {
            match u {
                Update::Problems | Update::Status => refresh(&s, ui),
                Update::Message { error, text } => ui.toast(text, error),
                Update::Edit {
                    label,
                    edits,
                    reply,
                } => match s.app.plan_edits(&edits) {
                    Ok(plan) if !plan.is_empty() => review(
                        ui,
                        label.unwrap_or_else(|| "Edit from the language server".into()),
                        plan,
                        Some(reply),
                    ),
                    Ok(_) => reply.done(true, None),
                    Err(e) => {
                        reply.done(false, Some(e.to_string()));
                        ui.error(e.to_string());
                    }
                },
            }
        }
    });
}

/// The open code file's path, if a code file is open.
fn open_path(ui: Ui) -> Option<String> {
    ui.note().filter(|n| n.is_code()).map(|n| n.path)
}

fn mark(s: Severity) -> Mark {
    match s {
        Severity::Error => Mark::Error,
        Severity::Warning => Mark::Warning,
        Severity::Info => Mark::Info,
        Severity::Hint => Mark::Hint,
    }
}

/// Draw what the servers say now: the open file's problems, the status
/// bar, the trust banner, the Problems pane.
pub(crate) fn refresh(s: &Session, mut ui: Ui) {
    let path = open_path(ui);
    let mut view = LspView {
        trust: s.lsp.trust_question(),
        ..LspView::default()
    };
    if let Some(path) = &path {
        let problems = s.lsp.problems(path);
        view.errors = problems
            .iter()
            .filter(|p| p.severity == Severity::Error)
            .count();
        view.warnings = problems
            .iter()
            .filter(|p| p.severity == Severity::Warning)
            .count();
        let marks = problems
            .iter()
            .map(|p| (p.from, p.to, mark(p.severity)))
            .collect();
        with_code(ui, |c| c.set_problems(marks));
        redraw(ui);
    }
    view.status = s.lsp.status().into_iter().find_map(|st| match st.state {
        monk_app::lsp::ServerState::Starting => Some(format!("{}: starting", st.name)),
        monk_app::lsp::ServerState::Running(Some(busy)) => Some(format!("{}: {busy}", st.name)),
        monk_app::lsp::ServerState::Running(None) => None,
        monk_app::lsp::ServerState::Stopped(why) => Some(format!("{}: {why}", st.name)),
    });
    if *ui.lsp.peek() != view {
        ui.lsp.set(view);
    }
    let all = s.lsp.all_problems();
    if *ui.problems.peek() != all {
        ui.problems.set(all);
    }
}

/// A code file is shown, holding `text`: its server is told (and started,
/// or the folder's trust asked for).
pub(crate) fn shown(s: &Session, ui: Ui, path: &str, text: &str) {
    let language = monk_editor::lang::for_path(path).id;
    s.lsp.opened(path, language, text);
    refresh(s, ui);
}

/// The open file's text went from `before` by `edits`: each set of
/// changes goes to its server in turn.
pub(crate) fn changed(s: &Session, path: &str, before: &str, edits: &Edits) {
    let mut text = before.to_owned();
    for cs in edits {
        let next = monk_editor::apply_changes(&text, cs.changes());
        let splices: Vec<Splice> = cs
            .changes()
            .iter()
            .map(|c| Splice {
                from: c.from,
                to: c.to,
                insert: c.insert.clone(),
            })
            .collect();
        s.lsp.changed(path, &splices, &next);
        text = next;
    }
}

/// After typing: the list follows the word, or a completion is asked for
/// at the start of a word and after a trigger character (`.`).
pub(crate) fn typed(s: &Session, mut ui: Ui, may_open: bool) {
    let Some(path) = open_path(ui) else { return };
    let actions_open = ui.code_list.peek().as_ref().map(|l| l.kind) == Some(ListKind::Actions);
    if actions_open {
        close_list(ui);
    }
    ui.code_hover.set(None);
    let state = with_code(ui, |c| {
        let open = c.completion.is_some();
        let still = open && c.refilter_completion();
        let (word_from, _) = c.word_at_caret();
        let at = c.caret_offset();
        (open, still, c.char_before_caret(), at - word_from)
    });
    let Some((was_open, still, before, typed_len)) = state else {
        return;
    };
    if was_open && !still {
        ui.code_list.set(None);
    }
    if still {
        if *ui.code_incomplete.peek() {
            complete(s, ui, None);
        } else {
            redraw(ui);
        }
        return;
    }
    let Some(ch) = before.filter(|_| may_open) else {
        return;
    };
    let triggers = s.lsp.triggers(&path);
    if triggers.iter().any(|t| t.ends_with(ch)) {
        complete(s, ui, Some(ch));
    } else if (ch.is_alphanumeric() || ch == '_') && typed_len == ch.len_utf8() {
        complete(s, ui, None);
    }
}

fn next_request(mut ui: Ui) -> u64 {
    let g = *ui.code_req.peek() + 1;
    ui.code_req.set(g);
    g
}

/// Ask for completions at the caret (`trigger`: the character typed that
/// asked).
pub(crate) fn complete(s: &Session, mut ui: Ui, trigger: Option<char>) {
    let Some(path) = open_path(ui) else { return };
    let Some((at, anchor)) = with_code(ui, |c| (c.caret_offset(), c.word_at_caret().0)) else {
        return;
    };
    if !s.lsp.serves(&path) {
        return;
    }
    let generation = next_request(ui);
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.completion(&path, at, trigger, move |list| {
        let _ = tx.send(list);
    });
    ui.spawn(async move {
        let Ok(list) = rx.await else { return };
        if *ui.code_req.peek() != generation || open_path(ui).as_deref() != Some(path.as_str()) {
            return;
        }
        let items: Vec<Item> = list
            .items
            .iter()
            .map(|c| Item {
                label: c.label.clone(),
                detail: c.detail.clone(),
                kind: c.kind,
                filter: c.filter.clone(),
                sort: c.sort.clone(),
                preselect: c.preselect,
                deprecated: c.deprecated,
            })
            .collect();
        let shown = with_code(ui, |c| {
            let now = c.caret_offset();
            if now < anchor {
                c.show_completion(None);
                return false;
            }
            let query = c.slice(anchor, now);
            c.show_completion(Some(Popup::new(items, anchor, &query)));
            c.completion.is_some()
        });
        ui.code_items.set(list.items);
        ui.code_actions.set(Vec::new());
        ui.code_incomplete.set(list.incomplete);
        ui.code_list.set(Some(CodeList::default()));
        if shown == Some(true) {
            ui.code_hover.set(None);
        }
        redraw(ui);
    });
}

/// Close the list under the caret.
pub(crate) fn close_list(mut ui: Ui) {
    with_code(ui, |c| c.show_completion(None));
    ui.code_list.set(None);
}

/// Enter or Tab in the list: insert the completion (resolved first, for
/// an import it brings), or run the code action.
pub(crate) fn accept(s: &Session, ui: Ui) {
    let Some(path) = open_path(ui) else { return };
    let kind = ui.code_list.peek().as_ref().map(|l| l.kind);
    let Some(i) = with_code(ui, |c| c.completion.as_ref().and_then(Popup::selected)).flatten()
    else {
        return;
    };
    close_list(ui);
    if kind == Some(ListKind::Actions) {
        let Some(action) = ui.code_actions.peek().get(i).cloned() else {
            return;
        };
        return run_action(s, ui, &path, action);
    }
    let Some(item) = ui.code_items.peek().get(i).cloned() else {
        return;
    };
    if !item.resolvable() {
        return insert(s, ui, &item);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.resolve(&path, item, move |item| {
        let _ = tx.send(item);
    });
    let s = s.clone();
    ui.spawn(async move {
        if let Ok(item) = rx.await
            && open_path(ui).as_deref() == Some(path.as_str())
        {
            insert(&s, ui, &item);
        }
    });
}

fn insert(s: &Session, ui: Ui, item: &Completion) {
    let extra = item
        .extra
        .iter()
        .map(|e| Change::new(e.from, e.to, e.text.clone()))
        .collect();
    let now = now_ms();
    if let Some(step) = with_code(ui, |c| {
        c.complete(item.from, item.tail, &item.insert, item.snippet, extra, now)
    }) {
        finish(s, ui, step);
    }
}

/// A row of the list was clicked.
pub(crate) fn pick(s: &Session, ui: Ui, row: usize) {
    with_code(ui, |c| {
        if let Some(p) = c.completion.as_mut() {
            p.select_row(row);
        }
    });
    accept(s, ui);
}

/// The list as drawn, from the model (after each step).
pub(crate) fn list_view(ui: Ui) -> Option<CodeList> {
    let kind = ui
        .code_list
        .peek()
        .as_ref()
        .map_or(ListKind::Completion, |l| l.kind);
    with_code(ui, |c| {
        let p = c.completion.as_ref()?;
        let rows = p
            .shown()
            .map(|(_, it)| (it.kind, it.label.clone(), it.detail.clone(), it.deprecated))
            .collect();
        let doc = match kind {
            ListKind::Completion => p
                .selected()
                .and_then(|i| ui.code_items.peek().get(i).and_then(|c| c.doc.clone())),
            ListKind::Actions => None,
        };
        Some(CodeList {
            kind,
            rows,
            selected: p.selected_row(),
            doc,
        })
    })
    .flatten()
}

// What is under a place.

/// Show what is at byte `at` (line `line`, column `col` on the page): its
/// problems at once, then what the server says.
pub(crate) fn hover_at(s: &Session, mut ui: Ui, at: usize, line: usize, col: usize) {
    let Some(path) = open_path(ui) else { return };
    let problems: Vec<(&'static str, String, Option<String>)> = s
        .lsp
        .problems(&path)
        .into_iter()
        .filter(|p| p.from <= at && at <= p.to.max(p.from + 1))
        .map(|p| (p.severity.name(), p.message, p.source))
        .collect();
    let generation = next_request(ui);
    ui.code_hover.set((!problems.is_empty()).then(|| CodeHover {
        line,
        col,
        problems: problems.clone(),
        markdown: None,
    }));
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.hover(&path, at, move |h| {
        let _ = tx.send(h);
    });
    ui.spawn(async move {
        let Ok(h) = rx.await else { return };
        if *ui.code_req.peek() != generation {
            return;
        }
        if h.is_none() && problems.is_empty() {
            return ui.code_hover.set(None);
        }
        ui.code_hover.set(Some(CodeHover {
            line,
            col,
            problems,
            markdown: h.map(|h| h.markdown),
        }));
    });
}

/// Show what is under the caret (Ctrl+K Ctrl+I, F8).
pub(crate) fn hover_caret(s: &Session, ui: Ui) {
    let Some((at, (line, col))) = with_code(ui, |c| (c.caret_offset(), c.caret())) else {
        return;
    };
    hover_at(s, ui, at, line, col);
}

/// Hide what is shown about a place.
pub(crate) fn hover_off(mut ui: Ui) {
    if ui.code_hover.peek().is_some() {
        next_request(ui);
        ui.code_hover.set(None);
    }
}

// Going places.

/// Go to the definition of what is at byte `at` (F12, Ctrl+click).
pub(crate) fn definition(s: &Session, ui: Ui, at: Option<usize>) {
    let Some(path) = open_path(ui) else { return };
    let Some(at) = at.or_else(|| with_code(ui, |c| c.caret_offset())) else {
        return;
    };
    if !s.lsp.serves(&path) {
        return ui.toast("No language server serves this file.", false);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.definition(&path, at, move |t| {
        let _ = tx.send(t);
    });
    let s = s.clone();
    ui.spawn(async move {
        let Ok(targets) = rx.await else { return };
        let Some(t) = targets.into_iter().next() else {
            return ui.toast("No definition found.", false);
        };
        match t.path {
            Some(p) => go(&s, ui, &p, t.from, t.to),
            None => ui.toast(
                format!(
                    "Defined outside this folder: {}:{}",
                    t.abs.display(),
                    t.line
                ),
                false,
            ),
        }
    });
}

/// Open `path` and select bytes `from..to` in it.
fn go(s: &Session, ui: Ui, path: &str, from: usize, to: usize) {
    if open_path(ui).as_deref() != Some(path) {
        actions::open(s, ui, path);
    }
    if open_path(ui).as_deref() != Some(path) {
        return;
    }
    if let Some(step) = with_code(ui, |c| c.select(from, from.max(to))) {
        finish(s, ui, step);
        crate::bridge::code_focus();
    }
}

/// List the references to what is under the caret in the Search pane
/// (Shift+F12).
pub(crate) fn references(s: &Session, mut ui: Ui) {
    let Some(path) = open_path(ui) else { return };
    let Some((at, word)) = with_code(ui, |c| {
        let (a, b) = c.word_at_caret();
        (c.caret_offset(), c.slice(a, b))
    }) else {
        return;
    };
    if !s.lsp.serves(&path) {
        return ui.toast("No language server serves this file.", false);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.references(&path, at, move |files, outside| {
        let _ = tx.send((files, outside));
    });
    ui.spawn(async move {
        let Ok((files, outside)) = rx.await else {
            return;
        };
        let hits: usize = files.iter().map(|f| f.lines.len()).sum();
        let mut title = match hits {
            1 => format!("1 reference to {word}"),
            n => format!("{n} references to {word}"),
        };
        if outside > 0 {
            title.push_str(&format!(" ({outside} outside this folder)"));
        }
        {
            let mut g = ui.grep.write();
            if let Some(stop) = g.stop.take() {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            g.generation += 1;
            g.running = false;
            g.review = None;
            g.files = files;
            g.status = None;
            g.title = Some(title);
        }
        ui.panel.set(Panel::Search);
        ui.appearance.with_mut(|a| a.panel.open = true);
    });
}

// Edits across files.

/// F2: ask for the new name of the symbol under the caret.
pub(crate) fn rename_start(s: &Session, mut ui: Ui) {
    let Some(path) = open_path(ui) else { return };
    if !s.lsp.serves(&path) {
        return ui.toast("No language server serves this file.", false);
    }
    let Some((at, name)) = with_code(ui, |c| {
        let (a, b) = c.word_at_caret();
        (c.caret_offset(), c.slice(a, b))
    }) else {
        return;
    };
    if name.is_empty() {
        return ui.toast("Put the caret on a name to rename it.", false);
    }
    ui.code_rename.set(Some((at, name)));
    ui.code_bar.set(Some(CodeBar::Rename));
}

/// Rename to `name`: the server's edits are shown for review.
pub(crate) fn rename(s: &Session, mut ui: Ui, name: &str) {
    let Some(path) = open_path(ui) else { return };
    let Some((at, old)) = ui.code_rename.write().take() else {
        return;
    };
    ui.code_bar.set(None);
    let name = name.trim().to_owned();
    if name.is_empty() || name == old {
        return;
    }
    // The server's text and the files on disk must agree.
    if !actions::settle(s, ui) {
        return;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.rename(&path, at, &name, move |r| {
        let _ = tx.send(r);
    });
    let s = s.clone();
    ui.spawn(async move {
        match rx.await {
            Ok(Ok(edits)) => match s.app.plan_edits(&edits) {
                Ok(plan) => review(ui, format!("Rename {old} to {name}"), plan, None),
                Err(e) => ui.error(e.to_string()),
            },
            Ok(Err(e)) => ui.error(e),
            Err(_) => {}
        }
    });
}

fn review(
    mut ui: Ui,
    title: String,
    plan: Vec<monk_app::grep::FileChange>,
    reply: Option<monk_lsp::Reply>,
) {
    if plan.is_empty() {
        return ui.toast("Nothing would change.", false);
    }
    ui.review.set(Some(CodeReview {
        title,
        plan,
        reply: reply.map(|r| Arc::new(Mutex::new(Some(r)))),
    }));
    ui.modal.set(Modal::Review);
}

/// Write the reviewed edits.
pub(crate) fn apply_review(s: &Session, mut ui: Ui) {
    let Some(r) = ui.review.write().take() else {
        return;
    };
    ui.modal.set(Modal::None);
    if !actions::settle(s, ui) {
        return;
    }
    let done = s.app.replace_in_files(&r.plan);
    let n = done.written.len();
    ui.toast(
        format!("Changed {n} {}", if n == 1 { "file" } else { "files" }),
        false,
    );
    for (path, why) in &done.skipped {
        ui.error(format!("{path} was not changed: {why}"));
    }
    if let Some(reply) = r
        .reply
        .and_then(|m| m.lock().ok().and_then(|mut g| g.take()))
    {
        reply.done(done.skipped.is_empty(), None);
    }
    for path in &done.written {
        s.lsp.reread(path);
    }
    // The open file follows what was written.
    if let Some(path) = open_path(ui)
        && done.written.contains(&path)
    {
        actions::reload(s, ui);
    }
}

/// Drop the reviewed edits.
pub(crate) fn cancel_review(mut ui: Ui) {
    // Dropping the reply tells the server the edit was not made.
    ui.review.set(None);
    ui.modal.set(Modal::None);
}

/// Format the file (Shift+Alt+F): the server's edits go in as one undo
/// step.
pub(crate) fn format(s: &Session, ui: Ui) {
    let Some(path) = open_path(ui) else { return };
    let lang = monk_editor::lang::for_path(&path);
    let (tab, spaces) = if lang.indent == "\t" {
        (4, false)
    } else {
        (lang.indent.len().max(1) as u32, true)
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.format(&path, tab, spaces, move |r| {
        let _ = tx.send(r);
    });
    let s = s.clone();
    ui.spawn(async move {
        match rx.await {
            Ok(Ok(edits))
                if !edits.is_empty() && open_path(ui).as_deref() == Some(path.as_str()) =>
            {
                let changes = edits
                    .into_iter()
                    .map(|e| Change::new(e.from, e.to, e.text))
                    .collect();
                let now = now_ms();
                if let Some(step) = with_code(ui, |c| c.apply(changes, now)) {
                    finish(&s, ui, step);
                }
            }
            Ok(Err(e)) => ui.toast(e, false),
            _ => {}
        }
    });
}

/// Offer the code actions at the caret or selection (Ctrl+.), in the
/// list under the caret.
pub(crate) fn code_actions(s: &Session, mut ui: Ui) {
    let Some(path) = open_path(ui) else { return };
    let Some(((from, to), at)) = with_code(ui, |c| (c.selection(), c.caret_offset())) else {
        return;
    };
    let generation = next_request(ui);
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.actions(&path, from, to, move |a| {
        let _ = tx.send(a);
    });
    ui.spawn(async move {
        let Ok(actions) = rx.await else { return };
        if *ui.code_req.peek() != generation {
            return;
        }
        if actions.is_empty() {
            return ui.toast("No code actions here.", false);
        }
        let items: Vec<Item> = actions
            .iter()
            .enumerate()
            .map(|(i, a)| Item {
                label: a.title.clone(),
                kind: Some(
                    if a.kind.as_deref().is_some_and(|k| k.starts_with("quickfix")) {
                        "fix"
                    } else {
                        "action"
                    },
                ),
                filter: a.title.clone(),
                sort: format!("{i:05}"),
                preselect: a.preferred,
                ..Item::default()
            })
            .collect();
        with_code(ui, |c| c.show_completion(Some(Popup::new(items, at, ""))));
        ui.code_actions.set(actions);
        ui.code_list.set(Some(CodeList {
            kind: ListKind::Actions,
            ..CodeList::default()
        }));
        redraw(ui);
    });
}

fn run_action(s: &Session, mut ui: Ui, path: &str, action: monk_app::lsp::Action) {
    ui.code_actions.set(Vec::new());
    if !actions::settle(s, ui) {
        return;
    }
    let title = action.title.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    s.lsp.run_action(path, action, move |r| {
        let _ = tx.send(r);
    });
    let s = s.clone();
    ui.spawn(async move {
        match rx.await {
            Ok(Ok(edits)) if edits.is_empty() => {}
            Ok(Ok(edits)) => match s.app.plan_edits(&edits) {
                Ok(plan) => review(ui, title, plan, None),
                Err(e) => ui.error(e.to_string()),
            },
            Ok(Err(e)) => ui.error(e),
            Err(_) => {}
        }
    });
}

/// The folder's trust, answered in the banner.
pub(crate) fn trust(s: &Session, ui: Ui, yes: bool) {
    if let Err(e) = s.lsp.answer_trust(yes) {
        ui.error(format!("cannot trust the folder: {e}"));
    }
    refresh(s, ui);
}

/// A file changed on disk: a server that has it open is told.
pub(crate) fn on_disk(s: &Session, ui: Ui, paths: &[String]) {
    let open = open_path(ui);
    for p in paths {
        if open.as_deref() != Some(p.as_str()) {
            s.lsp.reread(p);
        }
    }
}

/// Open a problem from the Problems pane.
pub(crate) fn open_problem(s: &Session, ui: Ui, path: &str, from: usize, to: usize) {
    go(s, ui, path, from, to.max(from));
}
