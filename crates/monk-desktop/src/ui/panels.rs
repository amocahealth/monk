//! The sidebar, the right panel (backlinks, search) and the non-note
//! views (bases, images, other files).

use dioxus::prelude::*;
use monk_editor::path::base_name;
use monk_vault::FileKind;

use monk_app::appearance::Which;
use monk_app::commands::Hotkeys;

use crate::actions;
use crate::actions::look;
use crate::session::Session;
use crate::state::{Modal, Panel, Ui, View};
use crate::ui::icons::Icon;
use crate::ui::{panes, views};

#[component]
pub fn Sidebar() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    // Bumped by each capture: the box is created again, empty.
    let mut captured = use_signal(|| 0u64);
    let open_path = ui.view.read().path().map(str::to_owned);
    let files = ui.files.read().clone();
    let collapsed = ui.collapsed.read().clone();
    let width = ui.appearance.read().sidebar.width;
    let keys = Hotkeys::new(&s.app.config().app.hotkeys);
    let key = |id: &str| keys.chord(id).map(|c| c.label()).unwrap_or_default();
    let initial = s
        .name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    // A project has no notes, graph or capture (docs/adr/0026).
    let project = s.app.is_project();
    let nav: Vec<_> = [
        ("search", "Search", "search.open"),
        ("today", "Today", "daily.open"),
        ("plus", "New note", "note.new"),
        ("graph", "Graph", "graph.open"),
        ("command", "Commands", "palette.open"),
        ("settings", "Settings", "settings.open"),
    ]
    .into_iter()
    .filter(|(_, _, id)| !project || monk_app::commands::in_project(id))
    .collect();
    let kind = if project { "project" } else { "vault" };
    // The research views, once the vault has the research types.
    let research = !project && {
        let _ = ui.rev.read();
        s.app.has_research_types()
    };
    let vault_key = key("vault.switch");
    let hide_key = key("sidebar.toggle");
    rsx! {
        aside { class: "sidebar", style: "width: {width}px", "aria-label": "Files",
            Resizer { which: Which::Sidebar }
            div { class: "sidebar-head",
                button {
                    class: "vault-switch",
                    title: "{s.app.root().display()} ({kind})\nSwitch vault or folder ({vault_key})",
                    onclick: move |_| { let mut m = ui.modal; m.set(Modal::Vaults); },
                    span { class: if project { "vault-badge project" } else { "vault-badge" }, "aria-hidden": "true", "{initial}" }
                    span { class: "vault-name", "{s.name}" }
                    Icon { name: "updown" }
                }
                button {
                    class: "icon-button",
                    title: "Hide the sidebar ({hide_key})",
                    "aria-label": "Hide the sidebar",
                    onclick: move |_| look::toggle_side(ui, Which::Sidebar),
                    Icon { name: "sidebar-left" }
                }
            }
            nav { class: "side-nav", "aria-label": if project { "Project actions" } else { "Vault actions" },
                for (icon, label, id) in nav {
                    {
                        let s = s.clone();
                        let k = key(id);
                        rsx! {
                            button {
                                key: "{id}",
                                class: "nav-row",
                                title: "{label} ({k})",
                                onclick: move |_| actions::run_command(&s, ui, id),
                                Icon { name: icon }
                                span { class: "nav-label", "{label}" }
                                span { class: "nav-key", "{k}" }
                            }
                        }
                    }
                }
            }
            if !project {
                // Dioxus honours keys only in lists: a list of one.
                for k in [captured()] {
                    Capture { key: "{k}", focus: k > 0, on_done: move |()| captured += 1 }
                }
                panes::Widgets {}
            }
            if research {
                div { class: "section-title", "Research" }
                nav { class: "side-nav", "aria-label": "Research",
                    for (icon, label, id) in [
                        ("library", "Library", "research.library"),
                        ("scale", "Claims and evidence", "research.claims"),
                        ("bridge", "Bridges", "research.bridges"),
                    ] {
                        {
                            let s = s.clone();
                            rsx! {
                                button {
                                    key: "{id}",
                                    class: "nav-row",
                                    title: "{label}",
                                    onclick: move |_| actions::run_command(&s, ui, id),
                                    Icon { name: icon }
                                    span { class: "nav-label", "{label}" }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "section-title", "Files" }
            nav { class: "files", "aria-label": if project { "Files in the project" } else { "Files in the vault" },
                for f in files.into_iter().filter(|f| !hidden(&collapsed, &f.path)) {
                    {
                        let depth = f.path.matches('/').count();
                        let name = f.path.rsplit('/').next().unwrap_or(&f.path).to_owned();
                        let pad = format!("padding-left: {}px", 6 + depth * 14);
                        let folder = f.kind == FileKind::Folder;
                        let closed = folder && collapsed.contains(&f.path);
                        let current = open_path.as_deref() == Some(f.path.as_str());
                        let class = match (folder, closed, current) {
                            (true, true, _) => "file folder closed",
                            (true, false, _) => "file folder",
                            (false, _, true) => "file current",
                            (false, _, false) => "file",
                        };
                        let s = s.clone();
                        let path = f.path.clone();
                        rsx! {
                            div {
                                key: "{f.path}",
                                class,
                                style: "{pad}",
                                title: "{f.path}",
                                role: if folder { "button" } else { "link" },
                                "aria-expanded": folder.then_some(if closed { "false" } else { "true" }),
                                onclick: move |e| {
                                    if folder {
                                        let mut c = ui.collapsed;
                                        let mut set = c.write();
                                        if !set.remove(&path) {
                                            set.insert(path.clone());
                                        }
                                        return;
                                    }
                                    let m = e.modifiers();
                                    if m.ctrl() || m.meta() {
                                        actions::open_in_tab(&s, ui, &path);
                                    } else {
                                        actions::open(&s, ui, &path);
                                    }
                                },
                                if folder {
                                    Icon { name: "chevron-down", class: "chevron" }
                                } else {
                                    span { class: "file-spacer" }
                                }
                                span { class: "file-name", "{name}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Whether `path` is inside a closed folder. Looks up each folder above
/// it, so a project with thousands of closed folders stays quick.
fn hidden(collapsed: &std::collections::BTreeSet<String>, path: &str) -> bool {
    !collapsed.is_empty()
        && path
            .match_indices('/')
            .any(|(i, _)| collapsed.contains(&path[..i]))
}

/// The inner edge of a side: drag to resize it, double-click for its
/// default width. The move and the release are the window's (`ui::App`).
#[component]
pub(crate) fn Resizer(which: Which) -> Element {
    let ui = use_context::<Ui>();
    let dragging = ui.resizing.read().is_some_and(|(w, _, _)| w == which);
    rsx! {
        div {
            class: if dragging { "resizer dragging" } else { "resizer" },
            role: "separator",
            "aria-orientation": "vertical",
            title: "Drag to resize; double-click for the default width",
            onmousedown: move |e| {
                e.prevent_default();
                look::resize_start(ui, which, e.client_coordinates().x);
            },
            ondoubleclick: move |_| look::reset_width(ui, which),
        }
    }
}

#[component]
pub fn RightPanel() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let project = s.app.is_project();
    let panel = match *ui.panel.read() {
        p if project && !p.in_project() => Panel::Search,
        p => p,
    };
    let mut tab = ui.panel;
    let width = ui.appearance.read().panel.width;
    rsx! {
        aside { class: "panel", style: "width: {width}px",
            Resizer { which: Which::Panel }
            div { class: "tabs panel-tabs",
                for (p, label) in Panel::ALL.into_iter().filter(|(p, _)| !project || p.in_project()) {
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
                Panel::Search if project || ui.grep.read().title.is_some() => rsx! { crate::ui::search::ProjectSearch {} },
                Panel::Problems => rsx! { crate::ui::code::Problems {} },
                Panel::Research => rsx! { crate::ui::research::ResearchPane {} },
                Panel::Github => rsx! { crate::ui::github::GithubPane {} },
                Panel::Search => rsx! { Search { s: s.clone() } },
                Panel::Agent => rsx! { crate::ui::agent::AgentPanel {} },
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
    // Grouped by the section each link reaches (ADR 0034).
    let groups = s.app.backlinks_by_section(&path);
    rsx! {
        if groups.is_empty() {
            p { class: "muted", "No backlinks." }
        }
        for g in groups {
            {
                let head = match (&g.heading, g.found) {
                    (None, _) => None,
                    (Some(h), true) => Some(format!("# {h}")),
                    (Some(h), false) => Some(format!("# {h} (no such heading)")),
                };
                let key = g.heading.clone().unwrap_or_default();
                rsx! {
                    div { key: "{key}", class: "backlink-section",
                        if let Some(h) = head {
                            div { class: if g.found { "backlink-head" } else { "backlink-head broken" }, "{h}" }
                        }
                        for l in g.links {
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
    let mut field = use_signal(|| None::<std::rc::Rc<MountedData>>);
    // The global capture key or the tray asked for the box.
    use_effect(move || {
        if (ui.capture_focus)() > 0
            && let Some(f) = field.peek().clone()
        {
            spawn(async move {
                _ = f.set_focus(true).await;
            });
        }
    });
    rsx! {
        textarea {
            class: "capture",
            placeholder: "Quick capture… (Ctrl+Enter)",
            rows: "2",
            // After a capture the box is new and empty, ready for the next.
            onmounted: move |e| async move {
                field.set(Some(e.data()));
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
            {views::base_body(&r, &s, ui)}
        }
    }
}

/// A ` ```base ` block in a note: its views as tabs over a table, `this`
/// being the note.
#[component]
pub fn BaseBlock(path: String, yaml: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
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
            {views::base_body(&r, &s, ui)}
        }
    }
}

/// A ` ```chart ` block in a note (docs/adr/0031): its note is `this`; a
/// Cypher chart runs on a read-only handle.
#[component]
pub fn ChartBlock(path: String, yaml: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let dark = monk_app::charts::dark_of(ui.appearance.read().mode);
    match s.app.chart_block(&path, &yaml, dark) {
        Ok(out) => rsx! {
            div { class: "base-block chart-block",
                views::ChartFigure { out: views::Drawn(std::rc::Rc::new(out)) }
            }
        },
        Err(e) => rsx! { div { class: "error-box", "chart: {e}" } },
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
