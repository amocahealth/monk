//! The agent panel: ask in the vault's context, watch the answer stream
//! in with its tool calls, follow its citations (wikilinks), and decide
//! on every write it proposes: approve, edit then approve, or reject.
//! The same queue takes the writes `monk mcp` clients asked for. The
//! state is `monk_app::chat::ChatLog`; the worker is `monk_app::chat`.

use dioxus::prelude::*;
use monk_app::chat::{Answer, Entry, ProposalView};
use monk_editor::render::render_at;
use monk_vault::diff::DiffLine;

use crate::actions;
use crate::session::Session;
use crate::state::Ui;
use crate::ui::markdown::{Cx, nodes};

#[component]
pub fn AgentPanel() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let log = ui.chat.read().clone();
    let queued = s.app.queued_writes();
    let mut question = use_signal(String::new);
    // Bumped after a question is sent: the field starts over, empty.
    let mut sent = use_signal(|| 0u64);
    let (s_ask, s_review) = (s.clone(), s.clone());
    let mut ask = move || {
        let q = question.peek().trim().to_owned();
        if q.is_empty() || ui.chat.peek().busy {
            return;
        }
        actions::chat_ask(&s_ask, ui, &q);
        question.set(String::new());
        sent.with_mut(|n| *n += 1);
    };
    let mut ask_key = ask.clone();
    // An answer is not a note: its task boxes and embeds are read-only.
    let cx = Cx {
        depth: 1,
        ..Cx::new(s.clone(), ui)
    };

    rsx! {
        div { class: "agent",
            div { class: "agent-head",
                span { class: "muted", "Reads freely; writes only what you approve." }
                button { class: "link-button", title: "Start a new conversation", onclick: move |_| actions::chat_new(ui), "New" }
            }
            if queued > 0 {
                div { class: "agent-queue",
                    if queued == 1 { "1 write queued by MCP clients. " } else { "{queued} writes queued by MCP clients. " }
                    button { class: "link-button", disabled: log.busy, onclick: move |_| actions::chat_review(&s_review, ui), "Review" }
                }
            }
            div { class: "agent-log", role: "log", "aria-live": "polite",
                if log.entries.is_empty() {
                    p { class: "muted", "Ask about your notes. Answers cite the notes they come from." }
                }
                for (i, e) in log.entries.iter().enumerate() {
                    match e {
                        Entry::You(q) => rsx! { div { key: "{i}", class: "agent-you", "{q}" } },
                        Entry::Claude { text, thinking } => rsx! {
                            div { key: "{i}", class: "agent-answer",
                                if !thinking.is_empty() {
                                    details { class: "agent-thinking",
                                        summary { "Thinking" }
                                        div { "{thinking}" }
                                    }
                                }
                                {nodes(&render_at(text, 0), &cx)}
                            }
                        },
                        Entry::Tool { name, input, ok } => {
                            let mark = match ok {
                                None => "\u{2026}",
                                Some(true) => "\u{2713}",
                                Some(false) => "\u{2717}",
                            };
                            rsx! { div { key: "{i}", class: "agent-tool", title: "{input}", "{name} {mark}" } }
                        }
                        Entry::Notice { text, error } => rsx! {
                            div { key: "{i}", class: if *error { "agent-notice error" } else { "agent-notice" }, "{text}" }
                        },
                    }
                }
                if log.busy && log.waiting.is_empty() {
                    div { class: "muted", "Working\u{2026}" }
                }
            }
            for p in log.waiting.iter() {
                ProposalCard { key: "{p.id}", p: p.clone() }
            }
            div { key: "{sent}", class: "agent-ask",
                textarea {
                    placeholder: "Ask about your notes (Enter to send, Shift+Enter for a new line)",
                    "aria-label": "Question for the agent",
                    initial_value: "",
                    oninput: move |e| question.set(e.value()),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter && !e.modifiers().shift() {
                            e.prevent_default();
                            ask_key();
                        }
                    },
                }
                button { disabled: log.busy, onclick: move |_| ask(), "Ask" }
            }
        }
    }
}

/// A write waiting for the user: what it changes, and the three answers.
#[component]
fn ProposalCard(p: ProposalView) -> Element {
    let ui = use_context::<Ui>();
    let mut editing = use_signal(|| false);
    let mut edited = use_signal(|| p.text.clone());
    let mut reason = use_signal(String::new);
    let id = p.id;
    let can_edit = p.tool != "remember";
    rsx! {
        div { class: "proposal", role: "group", "aria-label": "Proposed change",
            div { class: "proposal-head",
                strong { "{p.tool}" }
                " "
                span { class: "proposal-target", "{p.target}" }
            }
            if !p.reason.is_empty() {
                p { class: "muted", "{p.reason}" }
            }
            if editing() {
                textarea {
                    class: "proposal-edit",
                    "aria-label": "Edited text",
                    initial_value: "{p.text}",
                    oninput: move |e| edited.set(e.value()),
                }
            } else if p.hunks.is_empty() {
                pre { class: "diff", "{p.text}" }
            } else {
                pre { class: "diff",
                    for h in p.hunks.iter() {
                        for l in h.lines.iter() {
                            match l {
                                DiffLine::Context(t) => rsx! { div { class: "diff-ctx", " {t}" } },
                                DiffLine::Removed(t) => rsx! { div { class: "diff-del", "-{t}" } },
                                DiffLine::Added(t) => rsx! { div { class: "diff-add", "+{t}" } },
                            }
                        }
                    }
                }
            }
            input {
                r#type: "text",
                class: "proposal-reason",
                placeholder: "Why not (optional, for a rejection)",
                "aria-label": "Rejection reason",
                initial_value: "",
                oninput: move |e| reason.set(e.value()),
            }
            div { class: "actions",
                if editing() {
                    button { onclick: move |_| actions::chat_decide(ui, id, Answer::Edited(edited.peek().clone())), "Approve edited" }
                    button { onclick: move |_| editing.set(false), "Back" }
                } else {
                    button { onclick: move |_| actions::chat_decide(ui, id, Answer::Approve), "Approve" }
                    if can_edit {
                        button { onclick: move |_| editing.set(true), "Edit" }
                    }
                }
                button { class: "danger", onclick: move |_| actions::chat_decide(ui, id, Answer::Reject(reason.peek().trim().to_owned())), "Reject" }
            }
        }
    }
}
