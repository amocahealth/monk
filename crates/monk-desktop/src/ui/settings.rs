//! The settings view (Ctrl+,): the keys `monk_app::settings` offers, a
//! page per section. Edits are collected across pages, shown as a diff of
//! `.monk/config.toml`, and written only when confirmed. The AI and
//! Embeddings pages are `ui::ai`.

use std::collections::BTreeMap;

use dioxus::prelude::*;
use monk_app::settings::{self, ConfigChange, Field, Kind, Section};
use monk_vault::diff::DiffLine;

use crate::session::Session;
use crate::state::{Modal, Ui};
use crate::ui::ai::{AiSettings, EmbedSettings};

#[component]
pub fn Settings(start: Section) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let fields = use_hook({
        let root = s.app.root().to_path_buf();
        move || settings::fields(&root).map_err(|e| e.to_string())
    });
    let edits = use_signal(BTreeMap::<String, String>::new);
    let mut review = use_signal(|| None::<ConfigChange>);
    let mut problem = use_signal(|| None::<String>);
    let mut section = use_signal(|| start);

    let fields = match fields {
        Ok(f) => f,
        Err(e) => {
            return rsx! {
                div { class: "modal-title", "Settings" }
                div { class: "notice", role: "alert", "{e}" }
            };
        }
    };
    let root = s.app.root().to_path_buf();
    let root_save = root.clone();
    let mut modal = ui.modal;
    let here = section();
    let on_page: Vec<Field> = fields
        .iter()
        .filter(|f| f.setting.section == here)
        .cloned()
        .collect();
    rsx! {
        div { class: "modal-title", "Settings" }
        p { class: "muted", "Saved in .monk/config.toml. Graph settings apply the next time the vault opens; AI settings, to the next question." }
        if let Some(change) = review() {
            if change.hunks.is_empty() {
                div { class: "muted", "Nothing changed." }
            } else {
                div { class: "diff", "aria-label": "Changes to .monk/config.toml",
                    for (h, hunk) in change.hunks.iter().enumerate() {
                        for (i, (n, line)) in hunk.numbered().into_iter().enumerate() {
                            {
                                let (class, mark, text) = match line {
                                    DiffLine::Added(t) => ("diff-line add", "+", t.clone()),
                                    DiffLine::Removed(t) => ("diff-line del", "-", t.clone()),
                                    DiffLine::Context(t) => ("diff-line", " ", t.clone()),
                                };
                                rsx! {
                                    div { key: "{h}-{i}", class,
                                        span { class: "diff-n", "{n}" }
                                        span { class: "diff-mark", "{mark}" }
                                        span { "{text}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "actions",
                button { onclick: move |_| review.set(None), "Back" }
                if !change.hunks.is_empty() {
                    button {
                        onclick: move |_| match settings::apply(&root_save, &change) {
                            Ok(()) => {
                                let agent = edits.peek().keys().any(|k| k.starts_with("agent."));
                                modal.set(Modal::None);
                                ui.toast("Settings saved", false);
                                if agent {
                                    crate::actions::chat_reload(ui);
                                }
                            }
                            Err(e) => ui.error(e.to_string()),
                        },
                        "Save"
                    }
                }
            }
        } else {
            div { class: "settings-layout",
                nav { class: "settings-nav", "aria-label": "Settings sections",
                    for sec in Section::ALL.iter().copied() {
                        button {
                            key: "{sec.label()}",
                            class: if sec == here { "on" } else { "" },
                            "aria-current": if sec == here { "page" } else { "false" },
                            onclick: move |_| section.set(sec),
                            "{sec.label()}"
                        }
                    }
                }
                div { class: "settings", key: "{here.label()}",
                    match here {
                        Section::Ai => rsx! { AiSettings { fields: on_page, edits } },
                        Section::Embeddings => rsx! { EmbedSettings { fields: on_page, edits } },
                        Section::Appearance => rsx! { SnippetList {} },
                        Section::About => rsx! { About {} },
                        _ => rsx! {
                            for f in on_page {
                                SettingRow { key: "{f.setting.key}", field: f.clone(), edits }
                            }
                        },
                    }
                }
            }
            if let Some(p) = problem() {
                div { class: "notice", role: "alert", "{p}" }
            }
            div { class: "actions",
                button { onclick: move |_| modal.set(Modal::None), "Cancel" }
                button {
                    onclick: move |_| {
                        let list: Vec<(String, String)> = edits.peek().clone().into_iter().collect();
                        match settings::preview(&root, &list) {
                            Ok(c) => {
                                problem.set(None);
                                review.set(Some(c));
                            }
                            Err(e) => problem.set(Some(e.to_string())),
                        }
                    },
                    "Review changes"
                }
            }
        }
    }
}

/// Settings > About: the product, this version and who makes it.
#[component]
fn About() -> Element {
    rsx! {
        dl { class: "about",
            for (label, value) in settings::about() {
                div { key: "{label}",
                    dt { "{label}" }
                    dd { "{value}" }
                }
            }
        }
    }
}

/// One setting: a checkbox, a list of choices, or a field. Fields are
/// uncontrolled; what is typed goes into `edits`, and a row made again
/// (another page, a new `key`) starts from the edit.
#[component]
pub(crate) fn SettingRow(field: Field, edits: Signal<BTreeMap<String, String>>) -> Element {
    let key = field.setting.key.to_owned();
    let id = format!("setting-{}", key.replace('.', "-"));
    let help = field.setting.help;
    let label = field.setting.label;
    let current = edits
        .peek()
        .get(&key)
        .cloned()
        .unwrap_or_else(|| field.value.clone());
    let mut set = move |v: String| {
        edits.write().insert(key.clone(), v);
    };
    let input = if field.kind == Kind::Bool {
        rsx! {
            input {
                id: "{id}",
                r#type: "checkbox",
                initial_checked: current == "true",
                onchange: move |e| set(e.checked().to_string()),
            }
        }
    } else if !field.setting.choices.is_empty() {
        rsx! {
            select { id: "{id}", onchange: move |e| set(e.value()),
                for c in field.setting.choices {
                    option { value: "{c}", selected: *c == current, "{c}" }
                }
            }
        }
    } else {
        rsx! {
            input {
                id: "{id}",
                r#type: "text",
                initial_value: "{current}",
                oninput: move |e| set(e.value()),
            }
        }
    };
    rsx! {
        div { class: "setting",
            label { r#for: "{id}", title: "{field.setting.key}", "{label}" }
            {input}
            div { class: "muted", "{help}" }
        }
    }
}

/// The CSS snippets in `.monk/snippets/`, each with a switch. A switch
/// takes effect at once; a refused snippet says why.
#[component]
fn SnippetList() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut round = use_signal(|| 0u64);
    let _ = round();
    let list = s.app.snippets();
    let s_reload = s.clone();
    rsx! {
        div { class: "snippets",
            div { class: "snippets-head",
                span { class: "snippets-title", "CSS snippets" }
                button {
                    class: "link-button",
                    onclick: move |_| {
                        crate::actions::reload_snippets(&s_reload, ui);
                        round.with_mut(|r| *r += 1);
                    },
                    "Reload"
                }
            }
            if list.is_empty() {
                p { class: "muted", "Put .css files in .monk/snippets/ to restyle the app. They may not load anything from outside." }
            }
            for sn in list {
                {
                    let s = s.clone();
                    let name = sn.name.clone();
                    rsx! {
                        label { key: "{sn.name}", class: "snippet",
                            input {
                                r#type: "checkbox",
                                checked: sn.enabled,
                                onchange: move |e| {
                                    match s.app.set_snippet(&name, e.checked()) {
                                        Ok(()) => crate::actions::reload_snippets(&s, ui),
                                        Err(err) => ui.error(err.to_string()),
                                    }
                                    round.with_mut(|r| *r += 1);
                                },
                            }
                            " {sn.name}"
                            if let Some(p) = &sn.problem {
                                span { class: "snippet-problem", " {p}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
