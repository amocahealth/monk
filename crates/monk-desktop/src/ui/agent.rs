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
use crate::state::{Modal, Ui};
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
    // A draft from a research view: the field starts over with it.
    let draft = ui.agent_draft.read().clone();
    use_effect(move || {
        let (n, text) = ui.agent_draft.read().clone();
        if n > 0 {
            question.set(text);
        }
    });
    let (s_ask, s_review) = (s.clone(), s.clone());
    let mut ask = move || {
        let q = question.peek().trim().to_owned();
        if q.is_empty() || ui.chat.peek().busy {
            return;
        }
        actions::chat_ask(&s_ask, ui, &q);
        question.set(String::new());
        sent.with_mut(|n| *n += 1);
        let mut d = ui.agent_draft;
        d.with_mut(|d| d.1.clear());
    };
    let mut ask_key = ask.clone();
    // The server and model, read again whenever a dialog (settings) closes.
    let root = s.app.root().to_path_buf();
    let agent_cfg = use_memo(move || {
        let _ = ui.modal.read();
        monk_core::Config::load(&root)
            .map(|c| c.agent)
            .unwrap_or_default()
    });
    let agent_cfg = agent_cfg();
    let server = if agent_cfg.is_claude_code() {
        "Claude Code"
    } else if agent_cfg.is_auto() {
        "Claude Code or Claude API"
    } else if agent_cfg.is_sglang() {
        "SGLang"
    } else if agent_cfg.is_local() {
        "local server"
    } else {
        "Claude API"
    };
    let mut modal = ui.modal;
    // An answer is not a note: its task boxes and embeds are read-only.
    let cx = Cx {
        depth: 1,
        answer: true,
        ..Cx::new(s.clone(), ui)
    };

    rsx! {
        div { class: "agent",
            div { class: "agent-head",
                span { class: "agent-model", title: "The model the agent uses, and where it runs", "{agent_cfg.model} \u{b7} {server}" }
                button {
                    class: "link-button",
                    title: "Choose the model server, the model and the API key",
                    onclick: move |_| modal.set(Modal::Settings(monk_app::settings::Section::Ai)),
                    "AI settings"
                }
                button { class: "link-button", title: "Start a new conversation", onclick: move |_| actions::chat_new(ui), "New" }
            }
            p { class: "muted agent-promise", "Reads freely; writes only what you approve." }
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
                        Entry::Claude { text, thinking } => {
                            // Once the question is done, the last answer can become a note.
                            let last = !log.busy
                                && !text.trim().is_empty()
                                && !log.entries[i + 1..].iter().any(|e| matches!(e, Entry::Claude { .. } | Entry::You(_)));
                            let question = log.question_of(i).unwrap_or_default().to_owned();
                            let (answer, s_save) = (text.clone(), s.clone());
                            rsx! {
                                div { key: "{i}", class: "agent-answer",
                                    if !thinking.is_empty() {
                                        details { class: "agent-thinking",
                                            summary { "Thinking" }
                                            div { "{thinking}" }
                                        }
                                    }
                                    {nodes(&render_at(text, 0), &cx)}
                                    if last {
                                        div { class: "answer-actions",
                                            button {
                                                class: "link-button",
                                                title: "Save this answer as a note in Answers/ (shown before it is written)",
                                                onclick: move |_| actions::answer_save_note(&s_save, ui, &question, &answer),
                                                "Save as note"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Entry::Sources(check) => rsx! {
                            div { key: "{i}", class: "agent-sources chips", role: "list", "aria-label": "Sources",
                                for c in check.sources.iter() {
                                    SourceChip { path: c.path.clone(), title: c.title.clone(), anchors: c.anchors.clone(), line: c.line }
                                }
                                for b in check.broken.iter() {
                                    span { class: "chip warn", role: "listitem", title: "{b.why}", "\u{26a0} {b.text}" }
                                }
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
            div { key: "{sent}-{draft.0}", class: "agent-ask",
                textarea {
                    placeholder: "Ask about your notes (Enter to send, Shift+Enter for a new line)",
                    "aria-label": "Question for the agent",
                    initial_value: "{draft.1}",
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

/// A note an answer cites, named with the headings or blocks cited in it;
/// a click opens the note.
#[component]
fn SourceChip(path: String, title: String, anchors: Vec<String>, line: Option<usize>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let target = path.clone();
    let label = match anchors.len() {
        0 => title.clone(),
        1 => format!("{title} \u{b7} {}", anchors[0]),
        n => format!("{title} \u{b7} {n} places"),
    };
    rsx! {
        button {
            class: "chip",
            role: "listitem",
            title: "Open {path}",
            // At the first heading or block cited, as a search hit opens.
            onclick: move |_| match line {
                Some(l) => actions::search::open_hit(&s, ui, &target, l, 1),
                None => actions::open(&s, ui, &target),
            },
            "{label}"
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
