//! The right panel's panes for the open note (outgoing links, unlinked
//! mentions, outline, tags, bookmarks, history) and the sidebar's widgets
//! (bookmarks, pinned bases, recent notes). They draw what `monk-app`
//! returns; clicks forward to `actions`.

use chrono::{Local, TimeZone};
use dioxus::prelude::*;
use monk_editor::path::base_name;
use monk_vault::diff::DiffLine;

use crate::actions;
use crate::session::Session;
use crate::state::{Panel, Ui};

fn open_path(ui: Ui) -> Option<String> {
    ui.view.read().path().map(str::to_owned)
}

/// A clickable row: a title and a muted line under it.
#[component]
fn Row(title: String, line: String, on_click: EventHandler<()>) -> Element {
    rsx! {
        div { class: "hit", onclick: move |_| on_click.call(()),
            div { class: "hit-title", "{title}" }
            if !line.is_empty() {
                div { class: "hit-line", "{line}" }
            }
        }
    }
}

#[component]
pub fn Outgoing() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let Some(path) = open_path(ui) else {
        return rsx! { p { class: "muted", "Open a note to see its links." } };
    };
    let links = s.app.outgoing(&path);
    rsx! {
        if links.is_empty() {
            p { class: "muted", "No outgoing links." }
        }
        for l in links {
            {
                let s = s.clone();
                let line = match (&l.path, &l.via) {
                    (None, _) => "not created yet".to_owned(),
                    (Some(p), Some(via)) => format!("{p} (property {via})"),
                    (Some(p), None) => p.clone(),
                };
                let to = l.path.clone().unwrap_or_else(|| l.target.clone());
                let title = if l.embed { format!("![[{}]]", l.target) } else { l.target.clone() };
                rsx! {
                    Row { key: "{l.target}", title, line, on_click: move |()| actions::open_link(&s, ui, &to) }
                }
            }
        }
    }
}

#[component]
pub fn Mentions() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let Some(path) = open_path(ui) else {
        return rsx! { p { class: "muted", "Open a note to find where it is named." } };
    };
    let found = s.app.mentions(&path);
    rsx! {
        if found.is_empty() {
            p { class: "muted", "No unlinked mentions." }
        }
        for m in found {
            {
                let s = s.clone();
                let (p, line) = (m.path.clone(), m.line);
                rsx! {
                    Row {
                        key: "{m.path}:{m.start}",
                        title: "{m.path}",
                        line: "{m.context}",
                        on_click: move |()| {
                            actions::open(&s, ui, &p);
                            actions::goto_line(ui, line);
                        },
                    }
                }
            }
        }
    }
}

#[component]
pub fn Outline() -> Element {
    let ui = use_context::<Ui>();
    let Some(note) = ui.note() else {
        return rsx! { p { class: "muted", "Open a note to see its headings." } };
    };
    let headings = monk_vault::content::outline(&note.text);
    rsx! {
        if headings.is_empty() {
            p { class: "muted", "No headings." }
        }
        for h in headings {
            {
                let pad = format!("padding-left: {}px", (h.level - 1) * 12);
                let line = h.line;
                let what = crate::state::Renaming::Heading {
                    path: note.path.clone(),
                    text: h.text.clone(),
                };
                rsx! {
                    div {
                        key: "{h.line}",
                        class: "outline-item",
                        style: "{pad}",
                        onclick: move |_| actions::goto_line(ui, line),
                        span { "{h.text}" }
                        button {
                            class: "link-button outline-rename",
                            title: "Rename this heading (links to it follow)",
                            onclick: move |e| {
                                e.stop_propagation();
                                let mut m = ui.modal;
                                m.set(crate::state::Modal::Rename(what.clone()));
                            },
                            "Rename"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn Tags() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let tags = s.app.tags();
    rsx! {
        if tags.is_empty() {
            p { class: "muted", "No tags yet." }
        }
        div { class: "tag-list",
            for (t, n) in tags {
                {
                    let mut ui = ui;
                    let query = format!("#{t}");
                    rsx! {
                        div {
                            key: "{t}",
                            class: "tag-row",
                            onclick: move |_| {
                                ui.search.set(query.clone());
                                ui.panel.set(Panel::Search);
                            },
                            span { class: "tag", "#{t}" }
                            span { class: "muted", "{n}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn Bookmarks() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let marks = s.app.bookmarks();
    let here = open_path(ui);
    let marked = here.as_ref().is_some_and(|p| marks.contains(p));
    let s_toggle = s.clone();
    rsx! {
        if here.is_some() {
            button {
                class: "link-button",
                onclick: move |_| actions::toggle_bookmark(&s_toggle, ui),
                if marked { "Remove this bookmark" } else { "Bookmark this" }
            }
        }
        if marks.is_empty() {
            p { class: "muted", "Nothing bookmarked." }
        }
        for p in marks {
            {
                let s = s.clone();
                let to = p.clone();
                rsx! { Row { key: "{p}", title: "{base_name(&p)}", line: "{p}", on_click: move |()| actions::open(&s, ui, &to) } }
            }
        }
    }
}

/// The open note's saved versions; one picked shows what restoring it
/// would change, and restores it on request.
#[component]
pub fn History() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let mut picked = use_signal(|| None::<String>);
    let Some(path) = open_path(ui) else {
        return rsx! { p { class: "muted", "Open a note to see its saved versions." } };
    };
    let versions = match s.app.versions(&path) {
        Ok(v) => v,
        Err(e) => return rsx! { div { class: "error-box", "{e}" } },
    };
    let diff = picked().map(|h| s.app.version_diff(&path, &h));
    rsx! {
        if versions.is_empty() {
            p { class: "muted", "No saved versions yet." }
        }
        for v in versions {
            {
                let when = Local
                    .timestamp_millis_opt(v.at)
                    .single()
                    .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_default();
                let hash = v.hash.clone();
                let class = if picked().as_deref() == Some(v.hash.as_str()) { "hit current" } else { "hit" };
                rsx! {
                    div { key: "{v.hash}{v.at}", class, onclick: move |_| picked.set(Some(hash.clone())),
                        div { class: "hit-title", "{when}" }
                        div { class: "hit-line", "{v.reason}, {v.size} bytes" }
                    }
                }
            }
        }
        match diff {
            Some(Ok(hunks)) if hunks.is_empty() => rsx! { p { class: "muted", "Same as now." } },
            Some(Ok(hunks)) => {
                let s = s.clone();
                let path = path.clone();
                rsx! {
                    pre { class: "diff",
                        for h in hunks.iter() {
                            for l in h.lines.iter() {
                                match l {
                                    DiffLine::Context(t) => rsx! { div { class: "diff-ctx", " {t}" } },
                                    DiffLine::Removed(t) => rsx! { div { class: "diff-del", "-{t}" } },
                                    DiffLine::Added(t) => rsx! { div { class: "diff-add", "+{t}" } },
                                }
                            }
                        }
                    }
                    button {
                        onclick: move |_| {
                            let hash = picked.peek().clone();
                            if let Some(h) = hash {
                                actions::restore_version(&s, ui, &path, &h);
                                picked.set(None);
                            }
                        },
                        "Restore this version"
                    }
                }
            }
            Some(Err(e)) => rsx! { div { class: "error-box", "{e}" } },
            None => rsx! {},
        }
    }
}

/// Bookmarks, pinned bases (bookmarked `.base` files) and recent notes,
/// above the file list.
#[component]
pub fn Widgets() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let marks = s.app.bookmarks();
    let (bases, notes): (Vec<String>, Vec<String>) =
        marks.into_iter().partition(|p| p.ends_with(".base"));
    let recent: Vec<String> = s.app.recent_files().into_iter().take(5).collect();
    let group = |title: &'static str, items: Vec<String>| {
        let s = s.clone();
        rsx! {
            if !items.is_empty() {
                div { class: "widget",
                    div { class: "widget-title", "{title}" }
                    for p in items {
                        {
                            let s = s.clone();
                            let to = p.clone();
                            rsx! {
                                div { key: "{p}", class: "file", title: "{p}", onclick: move |_| actions::open(&s, ui, &to),
                                    "{base_name(&p)}"
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    rsx! {
        {group("Bookmarks", notes)}
        {group("Pinned bases", bases)}
        {group("Recent", recent)}
    }
}
