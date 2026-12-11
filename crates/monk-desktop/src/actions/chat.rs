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
pub(crate) fn chat_ask(s: &Session, mut ui: Ui, question: &str) {
    let h = chat(s, ui);
    ui.chat.with_mut(|l| l.asked(question));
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
