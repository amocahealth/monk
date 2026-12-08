//! The sidebar, the right panel (backlinks, search) and the non-note
//! views (bases, images, other files).

use dioxus::prelude::*;
use monk_editor::path::base_name;
use monk_vault::FileKind;
use monk_vault::base::BaseResult;
use serde_json::Value;

use crate::actions;
use crate::session::Session;
use crate::state::{Modal, Panel, Ui, View};
use crate::ui::panes;

#[component]
pub fn Sidebar() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    // Bumped by each capture: the box is created again, empty.
    let mut captured = use_signal(|| 0u64);
    let open_path = ui.view.read().path().map(str::to_owned);
    let files = ui.files.read().clone();

    let s_today = s.clone();
    rsx! {
        aside { class: "sidebar",
            div { class: "vault-name", title: "{s.app.root().display()}", "{s.name}" }
            div { class: "actions",
                button { onclick: move |_| { let mut m = ui.modal; m.set(Modal::NewNote); }, title: "Ctrl+N", "New note" }
                button { onclick: move |_| actions::daily(&s_today, ui), title: "Ctrl+D", "Today" }
                button { onclick: move |_| { let mut m = ui.modal; m.set(Modal::Switcher); }, title: "Ctrl+O", "Open…" }
                button { onclick: move |_| { let mut m = ui.modal; m.set(Modal::Palette); }, title: "Ctrl+P", "Commands" }
            }
            div { class: "actions",
                button { onclick: move |_| { let mut m = ui.modal; m.set(Modal::Vaults); }, title: "Ctrl+Shift+O", "Vaults" }
                button { onclick: move |_| { let mut m = ui.modal; m.set(Modal::Settings); }, title: "Ctrl+,", "Settings" }
            }
            // Dioxus honours keys only in lists: a list of one.
            for k in [captured()] {
                Capture { key: "{k}", focus: k > 0, on_done: move |()| captured += 1 }
            }
            panes::Widgets {}
            nav { class: "files",
                for f in files {
                    {
                        let depth = f.path.matches('/').count();
                        let name = f.path.rsplit('/').next().unwrap_or(&f.path).to_owned();
                        let pad = format!("padding-left: {}px", 8 + depth * 14);
                        let folder = f.kind == FileKind::Folder;
                        let current = open_path.as_deref() == Some(f.path.as_str());
                        let class = match (folder, current) {
                            (true, _) => "file folder",
                            (false, true) => "file current",
                            (false, false) => "file",
                        };
                        let s = s.clone();
                        let path = f.path.clone();
                        rsx! {
                            div {
                                key: "{f.path}",
                                class,
                                style: "{pad}",
                                title: "{f.path}",
                                onclick: move |_| if !folder { actions::open(&s, ui, &path) },
                                "{name}"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn RightPanel() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let panel = *ui.panel.read();
    let mut tab = ui.panel;
    rsx! {
        aside { class: "panel",
            div { class: "tabs panel-tabs",
                for (p, label) in Panel::ALL {
                    button {
                        key: "{label}",
                        class: if panel == p { "tab active" } else { "tab" },
                        onclick: move |_| tab.set(p),
                        "{label}"
                    }
                }
            }
            match panel {
                Panel::Backlinks => rsx! { Backlinks { s: s.clone() } },
                Panel::Outgoing => rsx! { panes::Outgoing {} },
                Panel::Mentions => rsx! { panes::Mentions {} },
                Panel::Outline => rsx! { panes::Outline {} },
                Panel::Tags => rsx! { panes::Tags {} },
                Panel::Bookmarks => rsx! { panes::Bookmarks {} },
                Panel::History => rsx! { panes::History {} },
                Panel::Search => rsx! { Search { s: s.clone() } },
            }
        }
    }
}

#[component]
fn Backlinks(s: Session) -> Element {
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let Some(path) = ui.view.read().path().map(str::to_owned) else {
        return rsx! { p { class: "muted", "Open a note to see what links to it." } };
    };
    let links = s.app.backlinks(&path);
    rsx! {
        if links.is_empty() {
            p { class: "muted", "No backlinks." }
        }
        for l in links {
            {
                let s = s.clone();
                let p = l.path.clone();
                rsx! {
                    div { key: "{l.path}", class: "hit", onclick: move |_| actions::open(&s, ui, &p),
                        div { class: "hit-title", "{l.title}" }
                        div { class: "hit-line", "{l.line}" }
                    }
                }
            }
        }
    }
}

/// The quick-capture box: Ctrl+Enter appends the text to today's note.
/// Like every text field here it is uncontrolled (the page keeps what is
/// typed; Rust reads it from the events), so fast typing never loses keys.
#[component]
fn Capture(focus: bool, on_done: EventHandler<()>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut text = use_signal(String::new);
    rsx! {
        textarea {
            class: "capture",
            placeholder: "Quick capture… (Ctrl+Enter)",
            rows: "2",
            // After a capture the box is new and empty, ready for the next.
            onmounted: move |e| async move {
                if focus {
                    _ = e.set_focus(true).await;
                }
            },
            oninput: move |e| text.set(e.value()),
            onkeydown: move |e| {
                if e.key() == Key::Enter && (e.modifiers().ctrl() || e.modifiers().meta()) {
                    e.prevent_default();
                    if actions::capture(&s, ui, &text.peek()) {
                        on_done.call(());
                    }
                }
            },
        }
    }
}

#[component]
fn Search(s: Session) -> Element {
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let mut query = ui.search;
    let q = query.read().clone();
    let hits = s.app.search(&q, 50);
    rsx! {
        input {
            class: "search",
            r#type: "search",
            placeholder: "Search notes",
            initial_value: "{q}",
            oninput: move |e| query.set(e.value()),
            onmounted: move |e| async move { _ = e.set_focus(true).await; },
        }
        for h in hits {
            {
                let s = s.clone();
                let p = h.path.clone();
                rsx! {
                    div { key: "{h.path}", class: "hit", onclick: move |_| actions::open(&s, ui, &p),
                        div { class: "hit-title", "{h.title}" }
                        div { class: "hit-line", "{h.snippet}" }
                    }
                }
            }
        }
    }
}

/// A `.base` file: its views as tabs, the chosen view as a table.
#[component]
pub fn BaseView() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let View::Base { path, result, .. } = ui.view.read().clone() else {
        return rsx! {};
    };
    let r = match result {
        Ok(r) => r,
        Err(e) => return rsx! { div { class: "error-box", "{path}: {e}" } },
    };
    rsx! {
        div { class: "base",
            h1 { class: "note-title", "{base_name(&path)}" }
            div { class: "tabs",
                for (i, v) in r.views.iter().enumerate() {
                    {
                        let s = s.clone();
                        let name = v.name.clone();
                        rsx! {
                            button {
                                key: "{i}",
                                class: if i == r.view { "tab active" } else { "tab" },
                                onclick: move |_| actions::base_view(&s, ui, name.clone()),
                                "{v.name}"
                            }
                        }
                    }
                }
            }
            for w in r.warnings.iter() {
                div { class: "warning", "{w}" }
            }
            {base_table(&r, &s, ui)}
        }
    }
}

/// A base result's rows as a table, a row opening its note, and the count.
pub fn base_table(r: &BaseResult, s: &Session, ui: Ui) -> Element {
    rsx! {
        table {
            thead { tr { for c in r.columns.iter() { th { "{c.label}" } } } }
            tbody {
                for row in r.rows.iter() {
                    {
                        let s = s.clone();
                        let p = row.path.clone();
                        rsx! {
                            tr { key: "{row.path}", class: "row", onclick: move |_| actions::open(&s, ui, &p),
                                for c in r.columns.iter() {
                                    td { "{cell(row.values.get(&c.key))}" }
                                }
                            }
                        }
                    }
                }
            }
        }
        div { class: "muted", "{r.rows.len()} of {r.total} rows" }
    }
}

/// A ` ```base ` block in a note: its views as tabs over a table, `this`
/// being the note.
#[component]
pub fn BaseBlock(path: String, yaml: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut view = use_signal(|| None::<String>);
    let result = s.app.base_in(&path, &yaml, view().as_deref());
    let r = match result {
        Ok(r) => r,
        Err(e) => return rsx! { div { class: "error-box", "base: {e}" } },
    };
    rsx! {
        div { class: "base base-block",
            if r.views.len() > 1 {
                div { class: "tabs",
                    for (i, v) in r.views.iter().enumerate() {
                        {
                            let name = v.name.clone();
                            rsx! {
                                button {
                                    key: "{i}",
                                    class: if i == r.view { "tab active" } else { "tab" },
                                    onclick: move |e| {
                                        e.stop_propagation();
                                        view.set(Some(name.clone()));
                                    },
                                    "{v.name}"
                                }
                            }
                        }
                    }
                }
            }
            for w in r.warnings.iter() {
                div { class: "warning", "{w}" }
            }
            {base_table(&r, &s, ui)}
        }
    }
}

fn cell(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "✓" } else { "" }.to_owned(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| cell(Some(x)))
            .collect::<Vec<_>>()
            .join(", "),
        Some(other) => other.to_string(),
    }
}

#[component]
pub fn FileView() -> Element {
    let ui = use_context::<Ui>();
    match ui.view.read().clone() {
        View::Image {
            path,
            url: Some(url),
        } => rsx! {
            div { class: "image-view", h1 { class: "note-title", "{base_name(&path)}" } img { src: "{url}", alt: "{path}" } }
        },
        View::Image { path, url: None } | View::Other { path } => rsx! {
            div { class: "empty", "{path} can't be shown here yet." }
        },
        _ => rsx! {},
    }
}
