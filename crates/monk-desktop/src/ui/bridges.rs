//! Bridges between fields (docs/research.md): suggestions of notes that
//! say much the same thing in different fields (or far apart in one),
//! concepts with their Wikidata and MeSH ids, and a map of how the fields
//! link to each other. The Research pane's concept view shows a concept's
//! ids, its `same_as` notes, and the same concept in the user's other
//! vaults (read-only, from long-term memory).
//!
//! Everything here is a suggestion: accepting a bridge or an id is a plan
//! reviewed before it is written; dismissing one is remembered.

use dioxus::prelude::*;
use monk_app::bridges::{Accept, BridgeView, NoMemory};
use monk_app::research::model::bridges::{Bridge, ConceptRow};
use monk_app::research::model::ident::IdKind;
use monk_app::research::model::ontology::Candidate;

use crate::actions::research::{self as act, Computed};
use crate::session::Session;
use crate::state::{BridgesTab, Ui};
use crate::ui::research::{IdLinks, NoteLink};

/// What "Ask the agent for analogies" puts in the agent's box.
const ANALOGY_PROMPT: &str = "Look for analogies across the fields in this vault: claims or concepts in one field with the same shape as claims or concepts in another (a mechanism, a trade-off, a failure mode). For each, name both notes and say what carries over and what does not. Propose any link as a write for me to review.";

#[component]
pub fn BridgesView() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let st = ui.research.read().clone();
    let view = use_signal(|| None::<Result<BridgeView, String>>);
    // Compare once when the tab opens; "Compare again" after that.
    use_hook({
        let s = s.clone();
        move || act::compute_bridges(&s, ui, view)
    });
    let concepts = s.app.concepts();
    let n_fields = concepts
        .iter()
        .filter(|c| c.note.note_type.as_deref() == Some("Field"))
        .count();
    let n_concepts = concepts.len() - n_fields;
    let n_suggested = match &*view.read() {
        Some(Ok(v)) => v.suggestions.len() + v.matches.len(),
        _ => 0,
    };
    let counts = [n_suggested, concepts.len(), n_fields];
    let mut r = ui.research;
    rsx! {
        div { class: "research-view bridges",
            header { class: "rv-head",
                div {
                    h1 { class: "note-title", "Bridges" }
                    p { class: "muted rv-stats",
                        "{n_concepts} concepts \u{b7} {n_fields} fields \u{b7} {n_suggested} suggestions"
                    }
                }
                div { class: "rv-actions",
                    button {
                        title: "Fills in the agent's question box; you send it. The agent's edits wait for your approval.",
                        onclick: move |_| act::ask_agent(ui, ANALOGY_PROMPT.to_owned()),
                        "Ask the agent for analogies..."
                    }
                }
            }
            div { class: "segmented", role: "tablist", "aria-label": "Bridges",
                for (i, (tab, label)) in BridgesTab::ALL.iter().copied().enumerate() {
                    button {
                        key: "{label}",
                        role: "tab",
                        class: if st.bridges_tab == tab { "on" } else { "" },
                        "aria-selected": "{st.bridges_tab == tab}",
                        onclick: move |_| r.write().bridges_tab = tab,
                        "{label} "
                        span { class: "muted", "{counts[i]}" }
                    }
                }
            }
            match st.bridges_tab {
                BridgesTab::Suggestions => rsx! { Suggestions { view } },
                BridgesTab::Concepts => rsx! { Concepts { rows: concepts } },
                BridgesTab::Fields => rsx! { FieldMapView { view } },
            }
        }
    }
}

#[component]
fn Suggestions(view: Signal<Computed>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let st = ui.research.read().clone();
    let mut r = ui.research;
    let s_again = s.clone();
    let controls = rsx! {
        div { class: "rv-filters",
            label { class: "muted rv-similarity",
                "Similarity at least "
                input {
                    r#type: "range",
                    min: "30",
                    max: "95",
                    step: "5",
                    "aria-label": "Lowest similarity",
                    initial_value: "{st.min_similarity}",
                    oninput: move |e| {
                        if let Ok(v) = e.value().parse() {
                            r.write().min_similarity = v;
                        }
                    },
                }
                " {st.min_similarity as f32 / 100.0:.2}"
            }
            label { class: "muted",
                input {
                    r#type: "checkbox",
                    checked: st.show_settled,
                    onchange: move |e| r.write().show_settled = e.checked(),
                }
                " Show dismissed"
            }
            button { onclick: move |_| act::compute_bridges(&s_again, ui, view), "Compare again" }
            if let Some((a, b)) = st.field_pair.clone() {
                button {
                    class: "chip on",
                    title: "Show bridges between every field",
                    onclick: move |_| r.write().field_pair = None,
                    "{a} \u{2194} {b} \u{d7}"
                }
            }
        }
    };
    let body = match &*view.read() {
        None => {
            rsx! { p { class: "busy", role: "status", "Comparing concepts and claims\u{2026}" } }
        }
        Some(Err(e)) => rsx! {
            div { class: "notice", role: "alert",
                p { "Bridges compare what notes say, so they need an embedding model: {e}" }
            }
        },
        Some(Ok(v)) => {
            let keep = |b: &&Bridge| match &st.field_pair {
                None => true,
                Some((x, y)) => {
                    let (p, q) = (&b.clusters.0, &b.clusters.1);
                    (p == x && q == y) || (p == y && q == x)
                }
            };
            let matches: Vec<Bridge> = v.matches.iter().filter(keep).cloned().collect();
            let suggested: Vec<Bridge> = v.suggestions.iter().filter(keep).cloned().collect();
            rsx! {
                p { class: "muted", "Compared {v.compared} concepts, claims and hypotheses with {v.model}. Notes already linked are left out." }
                if !matches.is_empty() {
                    h3 { class: "rv-sub", "The same id" }
                    ul { class: "bridge-list", role: "list",
                        for b in matches {
                            BridgeCard { key: "{b.key}", b: b.clone(), view }
                        }
                    }
                }
                if !suggested.is_empty() {
                    h3 { class: "rv-sub", "Alike across fields" }
                }
                if suggested.is_empty() && v.matches.is_empty() {
                    p { class: "ok-text", "Nothing to bridge at this similarity. Lower the bar, or write more about your concepts." }
                }
                ul { class: "bridge-list", role: "list",
                    for b in suggested {
                        BridgeCard { key: "{b.key}", b: b.clone(), view }
                    }
                }
            }
        }
    };
    rsx! {
        {controls}
        div { class: "rv-main bridges-main", {body} }
    }
}

#[component]
fn BridgeCard(b: Bridge, view: Signal<Computed>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let (s1, s2, s3) = (s.clone(), s.clone(), s.clone());
    let (a1, b1, a2, b2) = (
        b.a.path.clone(),
        b.b.path.clone(),
        b.a.path.clone(),
        b.b.path.clone(),
    );
    let key = b.key.clone();
    let distance = match (&b.shared_id, b.hops) {
        (Some(id), _) => format!("both {id}"),
        (None, Some(h)) => format!("{h} links apart"),
        (None, None) => "not linked".to_owned(),
    };
    rsx! {
        li { class: "bridge",
            div { class: "b-ends",
                span { class: "b-end",
                    NoteLink { path: b.a.path.clone(), title: b.a.title.clone() }
                    span { class: "badge", "{b.clusters.0}" }
                }
                span { class: "b-arrow", "aria-hidden": "true", "\u{2194}" }
                span { class: "b-end",
                    NoteLink { path: b.b.path.clone(), title: b.b.title.clone() }
                    span { class: "badge", "{b.clusters.1}" }
                }
                span { class: "b-score muted", title: "Similarity of what the two notes say", "{b.similarity:.2} \u{b7} {distance}" }
            }
            if let Some((x, y)) = b.why.clone() {
                div { class: "b-why",
                    blockquote { "{x}" }
                    blockquote { "{y}" }
                }
            }
            div { class: "rp-actions",
                button {
                    title: "Add same_as: [[{b.b.title}]] to {b.a.title}, after you review it",
                    onclick: move |_| act::accept_bridge(&s1, ui, &a1, &b1, Accept::SameAs),
                    "Link as same_as"
                }
                button {
                    title: "Add a See also line to {b.a.title}, after you review it",
                    onclick: move |_| act::accept_bridge(&s2, ui, &a2, &b2, Accept::SeeAlso),
                    "See also"
                }
                button {
                    class: "link-button",
                    onclick: move |_| act::dismiss_bridge(&s3, ui, &key, true, view),
                    "Dismiss"
                }
            }
        }
    }
}

#[component]
fn Concepts(rows: Vec<ConceptRow>) -> Element {
    let ui = use_context::<Ui>();
    let mut focus = use_signal(|| None::<String>);
    if rows.is_empty() {
        return rsx! {
            div { class: "rv-empty",
                p { "No concepts yet. A concept note defines an idea once; give it fields, and a Wikidata or MeSH id so the same idea meets across fields and vaults." }
                crate::ui::claims::NewNote { label: "New concept...", type_name: "Concept", prop: "", target: "" }
            }
        };
    }
    let _ = ui;
    rsx! {
        div { class: "rv-body",
            div { class: "rv-main",
                table { class: "rv-table base concept-table",
                    thead {
                        tr {
                            th { "Concept" }
                            th { "Field" }
                            th { "Ids" }
                            th { "Same as" }
                            th { class: "num", title: "Notes linked to it", "Links" }
                        }
                    }
                    tbody {
                        for c in rows {
                            {
                                let path = c.note.path.clone();
                                let on = focus.read().as_deref() == Some(c.note.path.as_str());
                                let mut ids = Vec::new();
                                if let Some(w) = c.wikidata.clone() { ids.push((IdKind::Wikidata, w)); }
                                if let Some(m) = c.mesh.clone() { ids.push((IdKind::Mesh, m)); }
                                let kind = c.note.note_type.clone().unwrap_or_default();
                                rsx! {
                                    tr {
                                        key: "{c.note.path}",
                                        class: if on { "row focus" } else { "row" },
                                        onclick: move |_| focus.set(Some(path.clone())),
                                        td {
                                            NoteLink { path: c.note.path.clone(), title: c.note.title.clone(), class: "rv-title" }
                                            if kind == "Field" { span { class: "badge", "field" } }
                                            if let Some(d) = c.definition.clone() { div { class: "muted rv-authors", "{d}" } }
                                        }
                                        td { "{c.fields.join(\", \")}" if c.fields.is_empty() { span { class: "muted", "{c.cluster}" } } }
                                        td {
                                            if ids.is_empty() { span { class: "muted", "none" } } else { IdLinks { ids } }
                                        }
                                        td {
                                            for (i, x) in c.same_as.iter().enumerate() {
                                                span { key: "{x.path}",
                                                    if i > 0 { ", " }
                                                    NoteLink { path: x.path.clone(), title: x.title.clone() }
                                                }
                                            }
                                        }
                                        td { class: "num", "{c.used_by}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            aside { class: "rv-side", "aria-label": "Selected concept",
                match focus() {
                    Some(p) => rsx! { ConceptDetail { key: "{p}", path: p.clone() } },
                    None => rsx! { p { class: "muted", "Pick a concept to find its Wikidata and MeSH ids and see it in your other vaults." } },
                }
            }
        }
    }
}

#[component]
fn FieldMapView(view: Signal<Computed>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let map = s.app.field_map();
    let counts = match &*view.read() {
        Some(Ok(v)) => monk_app::bridges::counts_by_pair(v),
        _ => Default::default(),
    };
    if map.fields.len() < 2 {
        return rsx! {
            div { class: "rv-empty",
                p { "One field so far. Give notes a fields property (a link to a Field note) to see how fields connect." }
            }
        };
    }
    let max = map
        .links
        .iter()
        .flatten()
        .copied()
        .max()
        .unwrap_or(1)
        .max(1);
    let mut r = ui.research;
    rsx! {
        p { class: "muted", "Links between notes in each pair of fields; the number in a corner is bridges suggested between them. Pick a cell to see those bridges." }
        div { class: "rv-main",
            table { class: "field-map",
                thead {
                    tr {
                        th {}
                        for (f, n) in map.fields.iter().zip(&map.sizes) {
                            th { key: "{f}", scope: "col", title: "{n} notes", "{f}" }
                        }
                    }
                }
                tbody {
                    for (a, row) in map.fields.iter().zip(&map.links) {
                        tr { key: "{a}",
                            th { scope: "row", "{a}" }
                            for (b, n) in map.fields.iter().zip(row) {
                                {
                                    let pair = if a <= b { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
                                    let bridges = counts.get(&pair).copied().unwrap_or(0);
                                    let shade = (*n * 100 / max).min(100);
                                    let (x, y) = (a.clone(), b.clone());
                                    rsx! {
                                        td {
                                            key: "{b}",
                                            class: if a == b { "fm-cell same" } else { "fm-cell" },
                                            style: "--shade: {shade}%",
                                            title: "{n} links between {a} and {b}; {bridges} bridges suggested",
                                            onclick: move |_| {
                                                let mut w = r.write();
                                                w.field_pair = Some((x.clone(), y.clone()));
                                                w.bridges_tab = BridgesTab::Suggestions;
                                            },
                                            span { class: "fm-n", "{n}" }
                                            if bridges > 0 { span { class: "fm-b", "{bridges}" } }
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
}

/// A concept's ids, with a lookup in Wikidata and MeSH, its `same_as`,
/// and the same concept in other vaults.
#[component]
pub(crate) fn ConceptDetail(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let found = use_signal(|| None::<Result<Vec<Candidate>, String>>);
    let row = s.app.concepts().into_iter().find(|c| c.note.path == path);
    let Some(c) = row else {
        return rsx! {};
    };
    let busy = ui.research.read().busy.clone();
    let waiting = busy.is_some();
    let mut ids = Vec::new();
    if let Some(w) = c.wikidata.clone() {
        ids.push((IdKind::Wikidata, w));
    }
    if let Some(m) = c.mesh.clone() {
        ids.push((IdKind::Mesh, m));
    }
    let s_look = s.clone();
    let look_path = path.clone();
    rsx! {
        section { class: "rp-section concept-detail",
            h3 { class: "rp-title", "{c.note.title}" }
            if let Some(d) = c.definition.clone() { p { "{d}" } }
            p { class: "muted",
                if c.fields.is_empty() { "No field \u{b7} grouped with {c.cluster}" } else { "{c.fields.join(\", \")}" }
            }
            if ids.is_empty() {
                p { class: "muted", "No Wikidata or MeSH id yet." }
            } else {
                IdLinks { ids }
            }
            div { class: "rp-actions",
                button {
                    disabled: waiting,
                    title: "Sends only the title, to wikidata.org and id.nlm.nih.gov; the answer is kept in .monk/cache/",
                    onclick: move |_| act::lookup_concept(&s_look, ui, &look_path, found),
                    "Find in Wikidata and MeSH..."
                }
            }
            if let Some(b) = busy { p { class: "busy", role: "status", "{b}" } }
            match &*found.read() {
                None => rsx! {},
                Some(Err(e)) => rsx! { p { class: "warning", "{e}" } },
                Some(Ok(list)) if list.is_empty() => rsx! { p { class: "muted", "Nothing found under that name." } },
                Some(Ok(list)) => rsx! {
                    ul { class: "rp-list candidates",
                        for (i, cand) in list.iter().enumerate() {
                            {
                                let (s, p, pick) = (s.clone(), path.clone(), cand.clone());
                                let ids = [
                                    cand.wikidata.clone().map(|w| format!("Wikidata {w}")),
                                    cand.mesh.clone().map(|m| format!("MeSH {m}")),
                                ]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(" \u{b7} ");
                                rsx! {
                                    li { key: "{i}",
                                        strong { "{cand.label}" }
                                        if let Some(d) = cand.description.clone() { span { class: "muted", " \u{2014} {d}" } }
                                        div { class: "muted mono", "{ids}" }
                                        button { class: "link-button", onclick: move |_| act::pick_concept_id(&s, ui, &p, &pick), "Use these ids" }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
        if !c.same_as.is_empty() {
            section { class: "rp-section",
                h4 { "Same as" }
                ul { class: "rp-list",
                    for x in c.same_as.iter() {
                        li { key: "{x.path}", NoteLink { path: x.path.clone(), title: x.title.clone() } }
                    }
                }
            }
        }
        Elsewhere { path: path.clone() }
    }
}

/// The same entity in the user's other vaults, from long-term memory:
/// read when asked (a read-only query of the memory store).
#[component]
fn Elsewhere(path: String) -> Element {
    let s = use_context::<Session>();
    let mut found = use_signal(|| None);
    let Some(found_now) = found.read().clone() else {
        return rsx! {
            section { class: "rp-section elsewhere",
                h4 { "In your other vaults" }
                button {
                    class: "link-button",
                    title: "Reads long-term memory on this computer (read-only)",
                    onclick: move |_| found.set(Some(s.app.elsewhere(&path))),
                    "Look in long-term memory"
                }
            }
        };
    };
    rsx! {
        section { class: "rp-section elsewhere",
            h4 { "In your other vaults" }
            match found_now {
                Ok(list) if list.is_empty() => rsx! {
                    p { class: "muted", "Not in long-term memory from another vault." }
                },
                Ok(list) => rsx! {
                    ul { class: "rp-list",
                        for e in list {
                            li { key: "{e.vault}/{e.path}",
                                span { class: "badge", "{e.vault}" }
                                " {e.title}"
                                if e.archived { span { class: "muted", " (left that vault)" } }
                                div { class: "muted mono", "{e.path}" }
                            }
                        }
                    }
                },
                Err(NoMemory::NoStore) => rsx! {
                    p { class: "muted", "No long-term memory yet: monk promote copies notes into it, from each vault." }
                },
                Err(NoMemory::NoEntity) => rsx! {
                    p { class: "muted", "Give the note a type to find it in other vaults." }
                },
                Err(NoMemory::Failed(e)) => rsx! { p { class: "warning", "Long-term memory could not be read: {e}" } },
            }
        }
    }
}

/// The Research pane for a concept or a field.
#[component]
pub(crate) fn ConceptPane(path: String) -> Element {
    rsx! { ConceptDetail { path } }
}
