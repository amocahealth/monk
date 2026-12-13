//! The main area as panes of tabs (`monk_app::layout`). The active pane's
//! shown tab is the live editor or view; every other pane, and a stacked
//! pane's other tabs, show a read-only preview that a click brings
//! forward. Also the dialog that saves and loads named workspaces.

use dioxus::prelude::*;
use monk_app::layout::{Direction, Pane};
use monk_editor::path::{base_name, ext_of, is_image};
use monk_editor::render::render_at;

use crate::actions;
use crate::session::Session;
use crate::state::Ui;
use crate::ui::markdown::{Cx, nodes};
use crate::ui::{Shade, ShownView, views};

#[component]
pub fn Panes() -> Element {
    let ui = use_context::<Ui>();
    let layout = ui.layout.read().clone();
    let class = match layout.direction {
        Direction::Right => "panes",
        Direction::Down => "panes down",
    };
    rsx! {
        div { class,
            for (i, pane) in layout.panes.into_iter().enumerate() {
                PaneView { key: "{i}", index: i, pane, active: i == layout.active }
            }
        }
    }
}

#[component]
fn PaneView(index: usize, pane: Pane, active: bool) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let class = if active { "pane active" } else { "pane" };
    let body = if pane.stacked {
        rsx! {
            div { class: "stack",
                for (t, path) in pane.tabs.iter().enumerate() {
                    {
                        let live = active && t == pane.active;
                        let s = s.clone();
                        rsx! {
                            div {
                                key: "{path}",
                                class: if live { "stack-column live" } else { "stack-column" },
                                onclick: move |_| if !live { actions::with_layout(&s, ui, |l| l.select(index, t)) },
                                div { class: "stack-title", "{title(path)}" }
                                if live { ShownView {} } else { Preview { path: path.clone() } }
                            }
                        }
                    }
                }
            }
        }
    } else if active {
        rsx! { ShownView {} }
    } else {
        match pane.current() {
            Some(path) => {
                let s = s.clone();
                let tab = pane.active;
                rsx! {
                    div { class: "pane-preview", onclick: move |_| actions::with_layout(&s, ui, |l| l.select(index, tab)),
                        Preview { path: path.to_owned() }
                    }
                }
            }
            None => rsx! { div { class: "empty", "No tab open." } },
        }
    };
    rsx! {
        section { class, "aria-label": "Pane {index + 1}",
            TabStrip { index, pane: pane.clone(), active }
            div { class: "pane-body", {body} }
        }
    }
}

/// A file's tab title: its name without `.md`.
fn title(path: &str) -> String {
    if let Some(id) = monk_app::terminal::id_of_tab(path)
        && let Some(ui) = try_consume_context::<Ui>()
        && let Some(t) = ui.terms.read().get(id)
    {
        return t.label();
    }
    if let Some(title) = monk_app::layout::app_tab_title(path) {
        return title.into();
    }
    let name = base_name(path);
    name.strip_suffix(".md").unwrap_or(name).to_owned()
}

#[component]
fn TabStrip(index: usize, pane: Pane, active: bool) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let (s_split, s_stack, s_close) = (s.clone(), s.clone(), s.clone());
    rsx! {
        div { class: "tab-strip", role: "tablist",
            for (t, path) in pane.tabs.iter().enumerate() {
                {
                    let shown = t == pane.active;
                    let class = match (shown, active) {
                        (true, true) => "tab shown active",
                        (true, false) => "tab shown",
                        _ => "tab",
                    };
                    let (s, s_x) = (s.clone(), s.clone());
                    rsx! {
                        div {
                            key: "{path}",
                            class,
                            role: "tab",
                            "aria-selected": "{shown}",
                            title: "{path}",
                            onclick: move |_| actions::with_layout(&s, ui, |l| l.select(index, t)),
                            onauxclick: move |e| {
                                // A middle click closes the tab.
                                if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary) {
                                    actions::with_layout(&s_x, ui, |l| l.close(index, t));
                                }
                            },
                            span { class: "tab-name", "{title(path)}" }
                            {
                                let s = s_x.clone();
                                rsx! {
                                    button {
                                        class: "tab-close",
                                        title: "Close tab",
                                        "aria-label": "Close {title(path)}",
                                        onclick: move |e| {
                                            e.stop_propagation();
                                            actions::with_layout(&s, ui, |l| l.close(index, t));
                                        },
                                        "\u{d7}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "tab-tools",
                button {
                    class: "link-button",
                    title: "Split right",
                    onclick: move |_| actions::with_layout(&s_split, ui, |l| {
                        l.active = index;
                        l.split(Direction::Right);
                    }),
                    "Split"
                }
                button {
                    class: if pane.stacked { "link-button on" } else { "link-button" },
                    title: "Stack this pane's tabs",
                    onclick: move |_| actions::with_layout(&s_stack, ui, |l| {
                        l.active = index;
                        l.toggle_stacked();
                    }),
                    "Stack"
                }
                if ui.layout.read().panes.len() > 1 {
                    button {
                        class: "link-button",
                        title: "Close this pane",
                        onclick: move |_| actions::with_layout(&s_close, ui, |l| {
                            l.active = index;
                            l.close_pane();
                        }),
                        "Close"
                    }
                }
            }
        }
    }
}

/// A file as it reads, without its editor: a note's text, a base's first
/// view, an image.
#[component]
fn Preview(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    if monk_app::terminal::id_of_tab(&path).is_some() {
        // A terminal keeps drawing in a pane that is not focused.
        return rsx! { super::terminal::TerminalTab { tab: path } };
    }
    if let Some(title) = monk_app::layout::app_tab_title(&path) {
        return rsx! { div { class: "empty", "{title}. Click to show it here." } };
    }
    match ext_of(&path).as_str() {
        "md" => {
            let Ok(doc) = s.app.read(&path) else {
                return rsx! { div { class: "empty", "{path} cannot be read." } };
            };
            let (_, body) = monk_app::embed::body(&doc.text);
            let cx = Cx {
                depth: 1,
                this: Some(path.clone()),
                ..Cx::new(s.clone(), ui)
            };
            rsx! {
                div { class: "editor preview",
                    h1 { class: "note-title", "{title(&path)}" }
                    {nodes(&render_at(&body, 0), &cx)}
                }
            }
        }
        "pdf" => {
            let n = s.app.highlights(&path).len();
            rsx! {
                div { class: "empty preview",
                    h1 { class: "note-title", "{title(&path)}" }
                    "PDF, {n} highlights. Click to read it."
                }
            }
        }
        "canvas" => match s.app.canvas(&path) {
            Ok(doc) => rsx! {
                div { class: "empty preview",
                    h1 { class: "note-title", "{title(&path)}" }
                    "{doc.canvas.nodes.len()} cards, {doc.canvas.edges.len()} links. Click to edit."
                }
            },
            Err(e) => rsx! { div { class: "error-box", "{e}" } },
        },
        "base" => match s.app.base(&path, None) {
            Ok(r) => rsx! {
                div { class: "base preview",
                    h1 { class: "note-title", "{title(&path)}" }
                    {views::base_body(&r, &s, ui)}
                }
            },
            Err(e) => rsx! { div { class: "error-box", "{path}: {e}" } },
        },
        _ if is_image(&path) => match actions::image_url(&s, ui, &path) {
            Some(url) => {
                rsx! { div { class: "image-view preview", img { src: "{url}", alt: "{path}" } } }
            }
            None => rsx! { div { class: "empty", "{path}" } },
        },
        _ => rsx! { div { class: "empty", "{path}" } },
    }
}

/// Save the layout under a name, or switch to a saved one.
#[component]
pub fn Workspaces() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut name = use_signal(String::new);
    let mut names = use_signal(|| s.app.layout_names());
    let s_save = s.clone();
    let mut save = move || {
        let n = name.peek().trim().to_owned();
        match s_save.app.save_named_layout(&n, &ui.layout.peek()) {
            Ok(()) => {
                names.set(s_save.app.layout_names());
                ui.toast(format!("Saved workspace {n}"), false);
            }
            Err(e) => ui.error(e.to_string()),
        }
    };
    let mut save_key = save.clone();
    rsx! {
        Shade {
            div { class: "modal-title", "Workspaces" }
            p { class: "muted", "A workspace is the open tabs and panes, kept under a name." }
            div { class: "row-input",
                input {
                    class: "modal-input",
                    r#type: "text",
                    placeholder: "Name",
                    "aria-label": "Workspace name",
                    onmounted: move |e| async move { _ = e.set_focus(true).await; },
                    oninput: move |e| name.set(e.value()),
                    onkeydown: move |e| if e.key() == Key::Enter { save_key() },
                }
                button { onclick: move |_| save(), "Save current" }
            }
            div { class: "picks",
                if names.read().is_empty() {
                    div { class: "muted", "No saved workspaces yet." }
                }
                for n in names.read().clone() {
                    {
                        let (s_load, s_del) = (s.clone(), s.clone());
                        let (n_load, n_del) = (n.clone(), n.clone());
                        rsx! {
                            div { key: "{n}", class: "pick",
                                span { class: "pick-title", "{n}" }
                                button {
                                    class: "link-button",
                                    onclick: move |_| match s_load.app.named_layout(&n_load) {
                                        Some(l) => actions::with_layout(&s_load, ui, |cur| *cur = l),
                                        None => ui.error(format!("no workspace {n_load}")),
                                    },
                                    "Load"
                                }
                                button {
                                    class: "link-button danger",
                                    onclick: move |_| match s_del.app.delete_named_layout(&n_del) {
                                        Ok(()) => names.set(s_del.app.layout_names()),
                                        Err(e) => ui.error(e.to_string()),
                                    },
                                    "Delete"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
