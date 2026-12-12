//! The agent chat panel: asking, reviewing proposals, sessions.

use dioxus::prelude::*;

use crate::session::Session;
use crate::state::{Panel, Ui};

/// The agent's worker, started on first use. Its events come back on a
/// channel read in the window's root scope, so they keep arriving while
/// the panel is hidden.
fn chat(s: &Session, mut ui: Ui) -> std::rc::Rc<monk_app::chat::ChatHandle> {
    if let Some(h) = ui.chat_handle.peek().clone() {
        return h;
    }
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = std::rc::Rc::new(s.app.start_chat(Default::default(), move |e| {
        _ = tx.send(e);
    }));
    ui.chat_handle.set(Some(handle.clone()));
    ui.spawn(async move {
        while let Some(e) = rx.recv().await {
            if matches!(e, monk_app::chat::ChatEvent::Proposal(_))
                && *ui.panel.peek() != Panel::Agent
            {
                let mut p = ui.panel;
                p.set(Panel::Agent);
                ui.toast("The agent proposes a change", false);
            }
            let mut log = ui.chat;
            log.with_mut(|l| l.apply(e));
        }
    });
    handle
}

/// Ask the agent `question`.
pub(crate) fn chat_ask(s: &Session, ui: Ui, question: &str) {
    chat_ask_as(s, ui, question, question);
}

/// Ask the agent `question`, shown in the panel as `shown` (a report's
/// request is long; the panel says what was asked for).
pub(crate) fn chat_ask_as(s: &Session, mut ui: Ui, shown: &str, question: &str) {
    let h = chat(s, ui);
    ui.chat.with_mut(|l| l.asked(shown));
    if !h.ask(question) {
        ui.chat.with_mut(|l| {
            l.apply(monk_app::chat::ChatEvent::Failed(
                "The agent stopped; reopen the vault.".into(),
            ))
        });
    }
}

/// Go through the writes `monk mcp` queued.
pub(crate) fn chat_review(s: &Session, mut ui: Ui) {
    let h = chat(s, ui);
    ui.chat.with_mut(monk_app::chat::ChatLog::reviewing);
    h.review_queue();
}

/// Forget the conversation.
pub(crate) fn chat_new(mut ui: Ui) {
    if ui.chat.peek().busy {
        return ui.error("Wait for the agent to finish first.");
    }
    if let Some(h) = ui.chat_handle.peek().as_ref() {
        h.new_session();
    }
    ui.chat.set(monk_app::chat::ChatLog::default());
}

/// The AI settings or a saved key changed: the agent is made anew before
/// the next question, in a new conversation.
/// (No worker yet: nothing to do, the first question reads the settings.)
pub(crate) fn chat_reload(ui: Ui) {
    if let Some(h) = ui.chat_handle.peek().as_ref() {
        h.reload();
    }
}

/// The user's answer to a proposal.
pub(crate) fn chat_decide(mut ui: Ui, id: u64, answer: monk_app::chat::Answer) {
    let Some(h) = ui.chat_handle.peek().clone() else {
        return;
    };
    ui.chat.with_mut(|l| l.decided(id, &answer));
    h.decide(id, answer);
}

/// Put a ` ```base ` or ` ```chart ` block from an answer at the end of
/// the open note, through the editor's save path.
pub(crate) fn answer_insert(s: &Session, mut ui: Ui, lang: &str, code: &str) {
    let Some(note) = ui.note() else {
        return ui.toast("Open a note to insert the block into.", true);
    };
    let (at, text) = monk_app::answers::append_block(&note.text, lang, code);
    super::end_edit(ui);
    super::apply_change(s, ui, &monk_editor::Change::new(at, at, text));
    if *ui.source.peek() {
        // The source textarea is uncontrolled: draw it again with the text.
        ui.source_gen.with_mut(|g| *g += 1);
        ui.source_doc.set(None);
    }
    ui.toast(format!("Added the {lang} block to {}", note.path), false);
}

/// Show the `.base` file a block from an answer would become; the plan
/// dialog writes it.
pub(crate) fn answer_save_base(s: &Session, ui: Ui, lang: &str, code: &str) {
    match s.app.plan_save_base(lang, code) {
        Ok(plan) => super::research::review(ui, plan),
        Err(e) => ui.error(e.to_string()),
    }
}

/// Show the note an answer would become; the plan dialog writes it.
pub(crate) fn answer_save_note(s: &Session, ui: Ui, question: &str, answer: &str) {
    match s.app.plan_answer_note(question, answer) {
        Ok(plan) => super::research::review(ui, plan),
        Err(e) => ui.error(e.to_string()),
    }
}

/// Send a report request to the agent panel, which shows the proposed
/// report for approval when it is written.
pub(crate) fn report_ask(s: &Session, mut ui: Ui, shown: &str, question: &str) {
    if ui.chat.peek().busy {
        return ui.error("Wait for the agent to finish first.");
    }
    ui.modal.set(crate::state::Modal::None);
    ui.panel.set(Panel::Agent);
    chat_ask_as(s, ui, shown, question);
}

/// Write the report at `path` as an infographic (or its PDF) in
/// `.monk/exports/` and open it.
pub(crate) fn infographic(s: &Session, ui: Ui, path: &str, pdf: bool) {
    match s.app.export_infographic(path, pdf) {
        Ok(file) => {
            if let Err(e) = crate::open::export(s.app.root(), &file) {
                return ui.error(e.to_string());
            }
            ui.toast(format!("Wrote {}", file.display()), false);
        }
        Err(e) => ui.error(e.to_string()),
    }
}
