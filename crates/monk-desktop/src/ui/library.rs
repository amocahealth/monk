//! The library: every `Source` note as a table to filter, sort and pick
//! from, or as a citation graph (cites, co-citation, coupling); the
//! library's health (citations no note answers, works written twice,
//! sources without a citekey); and the picked source in detail.
//!
//! Imports, lookups and exports are planned in `monk-app` and reviewed
//! before anything is written (`research::PlanDialog`).

use dioxus::prelude::*;
use monk_app::research::model::citegraph::Mode;
use monk_app::research::model::ident::IdKind;
use monk_app::research::model::library::{Library, SortBy, Source};

use crate::actions::research as act;
use crate::session::Session;
use crate::state::{ImportTab, Modal, Ui};
use crate::ui::graphsvg::{Camera, GraphCanvas, ZoomButtons};
use crate::ui::research::{NoteLink, SourceDetail};

/// Statuses offered in the table and for picked sources.
const STATUSES: [&str; 3] = ["to-read", "reading", "read"];

#[component]
pub fn LibraryView() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let lib = s.app.library();
    let st = ui.research.read().clone();
    let shown: Vec<Source> = st.filter.apply(&lib).into_iter().cloned().collect();
    let total = lib.sources.len();
    let to_read = lib
        .sources
        .iter()
        .filter(|s| s.status.eq_ignore_ascii_case("to-read"))
        .count();
    let cited = lib
        .sources
        .iter()
        .filter(|s| !s.cited_by.is_empty())
        .count();
    let focus = st.focus.as_ref().and_then(|p| lib.get(p)).cloned();
    let mut modal = ui.modal;
    let mut r = ui.research;

    rsx! {
        div { class: "research-view library",
            header { class: "rv-head",
                div {
                    h1 { class: "note-title", "Library" }
                    p { class: "muted rv-stats",
                        "{total} sources \u{00b7} {cited} cited in the vault \u{00b7} {to_read} to read"
                    }
                }
                div { class: "rv-actions",
                    button { class: "primary", onclick: move |_| modal.set(Modal::Import(ImportTab::File)), "Add sources..." }
                    button { onclick: move |_| modal.set(Modal::Import(ImportTab::Lookup)), "Add by DOI or arXiv..." }
                    ExportButton {}
                    div { class: "segmented", role: "tablist", "aria-label": "Show as",
                        button {
                            class: if st.graph { "" } else { "on" },
                            "aria-selected": "{!st.graph}",
                            onclick: move |_| r.write().graph = false,
                            "Table"
                        }
                        button {
                            class: if st.graph { "on" } else { "" },
                            "aria-selected": "{st.graph}",
                            onclick: move |_| r.write().graph = true,
                            "Citation graph"
                        }
                    }
                }
            }
            if total == 0 {
                EmptyLibrary {}
            } else {
                Filters { lib: lib.clone() }
                Health { lib: lib.clone() }
                div { class: "rv-body",
                    div { class: "rv-main",
                        if st.graph {
                            CiteGraphView {}
                        } else {
                            Picked { count: st.picked.len() }
                            SourceTable { rows: shown, picked: st.picked.clone(), focus: st.focus.clone() }
                        }
                    }
                    aside { class: "rv-side", "aria-label": "Selected source",
                        match focus {
                            Some(src) => rsx! { SourceDetail { src } },
                            None => rsx! { p { class: "muted", "Pick a source to see its record, who cites it and what it cites." } },
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn EmptyLibrary() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut modal = ui.modal;
    let has_types = s.app.has_research_types();
    rsx! {
        div { class: "empty rv-empty",
            h2 { "No sources yet" }
            p { "A source is a note of type Source: a paper, preprint, book, chapter, talk, dataset or web page. Import your reference manager's library, or add one work by its DOI." }
            div { class: "rv-actions",
                button { class: "primary", onclick: move |_| modal.set(Modal::Import(ImportTab::File)), "Import BibTeX or CSL-JSON..." }
                button { onclick: move |_| modal.set(Modal::Import(ImportTab::Zotero)), "From Zotero..." }
                button { onclick: move |_| modal.set(Modal::Import(ImportTab::Lookup)), "By DOI, arXiv or PubMed..." }
            }
            if !has_types {
                p { class: "muted",
                    "The research types (Source, Claim, Evidence, Concept and nine more) give each kind of note its folder, template and properties. "
                    button { class: "link-button", onclick: move |_| act::add_types(&s, ui), "Add them to this vault" }
                }
            }
        }
    }
}

/// Export the picked sources (or all) as a `.bib` file in the vault.
#[component]
fn ExportButton() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut open = use_signal(|| false);
    let mut name = use_signal(|| "references.bib".to_owned());
    let picked = ui.research.read().picked.len();
    let what = if picked == 0 {
        "all sources".to_owned()
    } else {
        format!("{picked} picked")
    };
    if !open() {
        return rsx! {
            button { title: "Write {what} as BibTeX, for Pandoc and LaTeX", onclick: move |_| open.set(true), "Export .bib" }
        };
    }
    rsx! {
        span { class: "inline-form",
            input {
                r#type: "text",
                initial_value: "references.bib",
                "aria-label": "BibTeX file in the vault",
                onmounted: move |e| async move { _ = e.set_focus(true).await; },
                oninput: move |e| name.set(e.value()),
                onkeydown: {
                    let s = s.clone();
                    move |e: KeyboardEvent| match e.key() {
                        Key::Enter => { open.set(false); act::export(&s, ui, &name.peek()); }
                        Key::Escape => open.set(false),
                        _ => {}
                    }
                },
            }
            button { class: "primary", onclick: move |_| { open.set(false); act::export(&s, ui, &name.peek()); }, "Export {what}" }
            button { class: "link-button", onclick: move |_| open.set(false), "Cancel" }
        }
    }
}

/// Search, facets and order.
#[component]
fn Filters(lib: Library) -> Element {
    let ui = use_context::<Ui>();
    let f = ui.research.read().filter.clone();
    let (kinds, statuses, fields) = lib.facets();
    let mut r = ui.research;
    let year = |v: String| v.trim().parse::<i32>().ok();
    rsx! {
        div { class: "rv-filters", role: "search",
            input {
                class: "rv-search",
                r#type: "search",
                initial_value: "{f.text}",
                placeholder: "Title, author, venue, citekey or DOI",
                "aria-label": "Search the library",
                oninput: move |e| r.write().filter.text = e.value(),
            }
            select {
                "aria-label": "Kind",
                onchange: move |e| r.write().filter.kind = e.value(),
                option { value: "", selected: f.kind.is_empty(), "Any kind" }
                for k in kinds {
                    option { key: "{k}", value: "{k}", selected: f.kind == k, "{k}" }
                }
            }
            select {
                "aria-label": "Reading status",
                onchange: move |e| r.write().filter.status = e.value(),
                option { value: "", selected: f.status.is_empty(), "Any status" }
                option { value: "none", selected: f.status == "none", "No status" }
                for st in statuses {
                    option { key: "{st}", value: "{st}", selected: f.status == st, "{st}" }
                }
            }
            if !fields.is_empty() {
                select {
                    "aria-label": "Field",
                    onchange: move |e| r.write().filter.field = e.value(),
                    option { value: "", selected: f.field.is_empty(), "Any field" }
                    for fl in fields {
                        option { key: "{fl}", value: "{fl}", selected: f.field == fl, "{fl}" }
                    }
                }
            }
            span { class: "rv-years",
                input {
                    r#type: "number",
                    placeholder: "From",
                    "aria-label": "From year",
                    initial_value: f.year_from.map(|y| y.to_string()).unwrap_or_default(),
                    oninput: move |e| r.write().filter.year_from = year(e.value()),
                }
                "\u{2013}"
                input {
                    r#type: "number",
                    placeholder: "To",
                    "aria-label": "To year",
                    initial_value: f.year_to.map(|y| y.to_string()).unwrap_or_default(),
                    oninput: move |e| r.write().filter.year_to = year(e.value()),
                }
            }
            label { class: "muted",
                input { r#type: "checkbox", checked: f.missing_ids, onchange: move |e| r.write().filter.missing_ids = e.checked() }
                " No identifier"
            }
            label { class: "muted",
                input { r#type: "checkbox", checked: f.uncited, onchange: move |e| r.write().filter.uncited = e.checked() }
                " Not cited"
            }
            span { class: "rv-sort",
                select {
                    "aria-label": "Sort by",
                    onchange: move |e| {
                        let v = e.value();
                        if let Some((by, _)) = SortBy::ALL.iter().find(|(_, l)| *l == v) {
                            r.write().filter.sort = *by;
                        }
                    },
                    for (by, label) in SortBy::ALL {
                        option { key: "{label}", value: "{label}", selected: f.sort == by, "{label}" }
                    }
                }
                button {
                    class: "link-button",
                    title: "Reverse the order",
                    "aria-pressed": "{f.reverse}",
                    onclick: move |_| { let mut w = r.write(); w.filter.reverse = !w.filter.reverse; },
                    if f.reverse { "\u{2191}" } else { "\u{2193}" }
                }
            }
        }
    }
}

/// What needs attention in the library.
#[component]
fn Health(lib: Library) -> Element {
    let ui = use_context::<Ui>();
    if lib.unresolved.is_empty() && lib.duplicates.is_empty() && lib.missing_citekey.is_empty() {
        return rsx! { p { class: "rv-health ok-text", "Every citation reaches a source, and no work is written down twice." } };
    }
    let mut modal = ui.modal;
    rsx! {
        div { class: "rv-health", role: "status",
            if !lib.unresolved.is_empty() {
                details {
                    summary { class: "chip warn", "{lib.unresolved.len()} citekeys no note has" }
                    ul { class: "rp-list",
                        for u in lib.unresolved.iter() {
                            li { key: "{u.key}",
                                span { class: "mono cite-missing", "@{u.key}" }
                                " in "
                                for (i, (p, t)) in u.notes.iter().enumerate() {
                                    span { key: "{p}", if i > 0 { ", " } NoteLink { path: p.clone(), title: t.clone() } }
                                }
                            }
                        }
                    }
                    button { class: "link-button", onclick: move |_| modal.set(Modal::Import(ImportTab::File)), "Import them from a bibliography..." }
                }
            }
            if !lib.duplicates.is_empty() {
                details {
                    summary { class: "chip warn", "{lib.duplicates.len()} works written twice" }
                    ul { class: "rp-list",
                        for d in lib.duplicates.iter() {
                            li { key: "{d.kind}{d.id}",
                                span { class: "mono", "{d.kind.label()} {d.id}" }
                                ": "
                                for (i, p) in d.paths.iter().enumerate() {
                                    span { key: "{p}", if i > 0 { ", " } NoteLink { path: p.clone(), title: crate::ui::research::title_of(p) } }
                                }
                            }
                        }
                    }
                }
            }
            if !lib.missing_citekey.is_empty() {
                details {
                    summary { class: "chip", "{lib.missing_citekey.len()} sources without a citekey" }
                    p { class: "muted", "Pandoc cites a source by its citekey. Export .bib makes one for each of these, or give the note a citekey property." }
                    ul { class: "rp-list",
                        for p in lib.missing_citekey.iter() {
                            li { key: "{p}", NoteLink { path: p.clone(), title: crate::ui::research::title_of(p) } }
                        }
                    }
                }
            }
        }
    }
}

/// Actions on the picked sources.
#[component]
fn Picked(count: usize) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    if count == 0 {
        return rsx! {};
    }
    rsx! {
        div { class: "rv-bulk", role: "toolbar", "aria-label": "Picked sources",
            span { "{count} picked" }
            for st in STATUSES {
                {
                    let s = s.clone();
                    rsx! { button { key: "{st}", onclick: move |_| act::set_status(&s, ui, st), "Mark {st}" } }
                }
            }
            button { class: "link-button", onclick: move |_| { let mut r = ui.research; r.write().picked.clear(); }, "Clear" }
        }
    }
}

#[component]
fn SourceTable(
    rows: Vec<Source>,
    picked: std::collections::BTreeSet<String>,
    focus: Option<String>,
) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let all: Vec<String> = rows.iter().map(|r| r.path.clone()).collect();
    let every = !all.is_empty() && all.iter().all(|p| picked.contains(p));
    let mut r = ui.research;
    if rows.is_empty() {
        return rsx! { p { class: "muted", "No source matches." } };
    }
    rsx! {
        div { class: "base rv-table",
            table {
                thead {
                    tr {
                        th { class: "rv-check",
                            input {
                                r#type: "checkbox",
                                "aria-label": "Pick every source shown",
                                checked: every,
                                onchange: move |e| {
                                    let mut w = r.write();
                                    if e.checked() { w.picked.extend(all.iter().cloned()); } else { w.picked.clear(); }
                                },
                            }
                        }
                        th { "Title" }
                        th { "Year" }
                        th { "Venue" }
                        th { "Kind" }
                        th { "Status" }
                        th { "Citekey" }
                        th { "Ids" }
                        th { class: "num", title: "Notes in the vault that cite it", "Cited" }
                    }
                }
                tbody {
                    for src in rows {
                        {
                            let path = src.path.clone();
                            let (p1, p2, p3) = (path.clone(), path.clone(), path.clone());
                            let is_picked = picked.contains(&path);
                            let is_focus = focus.as_deref() == Some(path.as_str());
                            let rr = &src.reference;
                            let authors = match rr.authors.as_slice() {
                                [] => String::new(),
                                [a] => a.display(),
                                [a, b] => format!("{}, {}", a.display(), b.display()),
                                [a, rest @ ..] => format!("{} and {} more", a.display(), rest.len()),
                            };
                            let year = rr.year.map(|y| y.to_string()).unwrap_or_default();
                            let venue = rr.venue.clone().unwrap_or_default();
                            let key = rr.citekey.clone().unwrap_or_default();
                            let ids: Vec<&str> = rr
                                .ids
                                .iter()
                                .filter(|(k, _)| matches!(k, IdKind::Doi | IdKind::Arxiv | IdKind::Pmid | IdKind::Isbn))
                                .map(|(k, _)| k.label())
                                .collect();
                            let status = src.status.clone();
                            let s = s.clone();
                            let class = match (is_focus, is_picked) {
                                (true, _) => "row focus",
                                (false, true) => "row picked",
                                _ => "row",
                            };
                            rsx! {
                                tr {
                                    key: "{path}",
                                    class,
                                    onclick: move |_| r.write().focus = Some(p1.clone()),
                                    td { class: "rv-check",
                                        input {
                                            r#type: "checkbox",
                                            "aria-label": "Pick {src.title}",
                                            checked: is_picked,
                                            onclick: move |e| e.stop_propagation(),
                                            onchange: move |e| {
                                                let mut w = r.write();
                                                if e.checked() { w.picked.insert(p2.clone()); } else { w.picked.remove(&p2); }
                                            },
                                        }
                                    }
                                    td { class: "rv-title-cell",
                                        NoteLink { path: path.clone(), title: src.title.clone(), class: "rv-title" }
                                        if !authors.is_empty() { div { class: "muted rv-authors", "{authors}" } }
                                    }
                                    td { class: "num", "{year}" }
                                    td { class: "rv-venue", "{venue}" }
                                    td { span { class: "badge", "{rr.kind}" } }
                                    td {
                                        select {
                                            class: "rv-status",
                                            "aria-label": "Status of {src.title}",
                                            onclick: move |e| e.stop_propagation(),
                                            onchange: move |e| {
                                                let v = e.value();
                                                match s.app.set_property(&p3, "status", &serde_json::Value::String(v)) {
                                                    Ok(_) => { let mut rev = ui.rev; rev += 1; }
                                                    Err(err) => ui.error(err.to_string()),
                                                }
                                            },
                                            option { value: "", selected: status.is_empty(), "\u{2014}" }
                                            for st in STATUSES {
                                                option { key: "{st}", value: "{st}", selected: status == st, "{st}" }
                                            }
                                            if !status.is_empty() && !STATUSES.contains(&status.as_str()) {
                                                option { value: "{status}", selected: true, "{status}" }
                                            }
                                        }
                                    }
                                    td { class: "mono rv-key", "{key}" }
                                    td { for k in ids { span { key: "{k}", class: "badge", "{k}" } } }
                                    td { class: "num", "{src.cited_by.len()}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The citation graph, three ways.
#[component]
fn CiteGraphView() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let st = ui.research.read().clone();
    let camera = use_signal(|| Camera::HOME);
    let view = s.app.cite_view(st.mode, st.min_weight);
    let weights: Vec<usize> = view.graph.edges.iter().map(|e| e.weight).collect();
    let mut r = ui.research;
    let explain = match st.mode {
        Mode::Cites => {
            "An arrow from each note to each source it cites. Grey nodes are citekeys no note has."
        }
        Mode::CoCitation => {
            "Sources cited together, weighted by how many notes cite both: they are likely about the same thing."
        }
        Mode::Coupling => {
            "Notes and sources that cite the same works, weighted by how many they share."
        }
    };
    let nodes = view.graph.nodes.len();
    let edges = view.graph.edges.len();
    rsx! {
        div { class: "graph-controls",
            div { class: "segmented", role: "tablist", "aria-label": "Citation graph",
                for (m, label) in Mode::ALL {
                    button {
                        key: "{label}",
                        class: if st.mode == m { "on" } else { "" },
                        "aria-selected": "{st.mode == m}",
                        onclick: move |_| r.write().mode = m,
                        "{label}"
                    }
                }
            }
            if st.mode != Mode::Cites {
                label { class: "muted",
                    "At least "
                    select {
                        "aria-label": "Lightest link",
                        onchange: move |e| r.write().min_weight = e.value().parse().unwrap_or(1),
                        for w in 1..=5usize {
                            option { key: "{w}", value: "{w}", selected: st.min_weight == w, "{w}" }
                        }
                    }
                    " shared"
                }
            }
            span { class: "muted", "{nodes} nodes, {edges} links" }
            ZoomButtons { camera }
        }
        p { class: "muted", "{explain}" }
        if edges == 0 {
            p { class: "muted", "Nothing to draw: no note cites a source this way yet. Cite with [@citekey] in a note, or link sources in a sources or cites property." }
        } else {
            GraphCanvas {
                laid: view.laid,
                camera,
                weights,
                label: "Citation graph",
                focus: st.focus.clone(),
                on_pick: move |p: String| r.write().focus = Some(p),
            }
        }
    }
}
