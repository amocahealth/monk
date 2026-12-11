//! The command palette (Ctrl/Cmd+P): every command in `monk_app::commands`,
//! fuzzy-filtered, with its key. Enter or a click runs it.

use dioxus::prelude::*;
use monk_app::commands::{COMMANDS, Command, Hotkeys};
use monk_editor::fuzzy::fuzzy_filter;

use crate::actions;
use crate::session::Session;
use crate::state::Ui;
use crate::ui::Shade;

#[component]
pub fn Palette() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut query = use_signal(String::new);
    let mut selected = use_signal(|| 0usize);
    let keys = Hotkeys::new(&s.app.config().app.hotkeys);
    let q = query.read().clone();
    // A project has no notes, graph or agent: their commands are left out.
    let project = s.app.is_project();
    let offered: Vec<Command> = COMMANDS
        .iter()
        .copied()
        .filter(|c| !project || monk_app::commands::in_project(c.id))
        .collect();
    let shown: Vec<Command> = fuzzy_filter(&q, &offered, |c| vec![c.name, c.id], offered.len())
        .into_iter()
        .copied()
        .collect();
    let sel = (*selected.read()).min(shown.len().saturating_sub(1));
    let (s_key, shown_key) = (s.clone(), shown.clone());
    rsx! {
        Shade {
            input {
                class: "modal-input",
                r#type: "text",
                placeholder: "Type a command",
                "aria-label": "Command",
                onmounted: move |e| async move { _ = e.set_focus(true).await; },
                oninput: move |e| {
                    query.set(e.value());
                    selected.set(0);
                },
                onkeydown: move |e| {
                    let n = shown_key.len();
                    match e.key() {
                        Key::ArrowDown if n > 0 => { e.prevent_default(); selected.set((sel + 1) % n); }
                        Key::ArrowUp if n > 0 => { e.prevent_default(); selected.set((sel + n - 1) % n); }
                        Key::Enter => {
                            e.prevent_default();
                            if let Some(c) = shown_key.get(sel) {
                                actions::run_command(&s_key, ui, c.id);
                            }
                        }
                        _ => {}
                    }
                },
            }
            div { class: "picks", role: "listbox",
                if shown.is_empty() {
                    div { class: "muted", "No command matches." }
                }
                for (i, c) in shown.into_iter().enumerate() {
                    {
                        let s = s.clone();
                        let key = keys.chord(c.id).map(|k| k.label()).unwrap_or_default();
                        rsx! {
                            div {
                                key: "{c.id}",
                                class: if i == sel { "pick selected" } else { "pick" },
                                role: "option",
                                onclick: move |_| actions::run_command(&s, ui, c.id),
                                span { class: "pick-title", "{c.name}" }
                                span { class: "pick-path", "{key}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
