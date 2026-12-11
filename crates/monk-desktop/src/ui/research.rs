//! Pieces the research views share: the review of a plan (an import, a
//! lookup, an export), the import dialog, and the Research pane beside a
//! note, which shows what the note is in the research graph: a source's
//! citations, a claim's evidence, a concept's fields and identifiers.
//!
//! Note text is always inserted as text. Links to DOIs and the like open
//! in the browser through `open::external`, which allows only web links.

use dioxus::prelude::*;
use monk_app::research::model::ident::IdKind;
use monk_vault::diff::DiffLine;

use crate::actions::{self, research as act};
use crate::session::Session;
use crate::state::{ImportTab, Modal, ResearchTab, Ui};

/// The plan under review: what it writes, file by file, with diffs.
#[component]
pub(crate) fn PlanDialog() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let Some(plan) = ui.plan.read().clone() else {
        return rsx! {};
    };
    let files = plan.files.len();
    let new = plan.files.iter().filter(|f| f.new).count();
    let changed = files - new;
    rsx! {
        div { class: "review plan", role: "dialog", "aria-label": "{plan.title}",
            h2 { "{plan.title}" }
            p { class: "plan-summary", "{plan.summary}" }
            p { class: "muted",
                "{new} new and {changed} changed files. Nothing is written until you press Write; a file that changed since is left alone, and a changed note keeps its old version in the history."
            }
            if !plan.notes.is_empty() {
                details { class: "plan-notes",
                    summary { "{plan.notes.len()} left as they are" }
                    ul {
                        for (i, n) in plan.notes.iter().enumerate() {
                            li { key: "{i}", "{n}" }
                        }
                    }
                }
            }
            div { class: "actions",
                button { onclick: move |_| act::cancel(ui), "Cancel" }
                button {
                    class: "primary",
                    onmounted: move |e| async move { _ = e.set_focus(true).await; },
                    onclick: move |_| act::apply(&s, ui),
                    "Write {files} files"
                }
            }
            div { class: "plan-files",
                for f in plan.files.iter() {
                    details { key: "{f.path}", class: "grep-file", open: files <= 3,
                        summary { class: "grep-path",
                            span { class: if f.new { "badge accent" } else { "badge" }, if f.new { "new" } else { "changed" } }
                            span { class: "grep-name", " {f.path}" }
                        }
                        div { class: "diff",
                            for (h, hunk) in f.hunks.iter().enumerate() {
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
                }
            }
        }
    }
}

/// Import a bibliography from a file, pasted text or Zotero, or add one
/// work by its identifier.
#[component]
pub(crate) fn ImportDialog(start: ImportTab) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut tab = use_signal(|| start);
    let mut path = use_signal(String::new);
    let mut pasted = use_signal(String::new);
    let mut collection = use_signal(String::new);
    let mut id = use_signal(String::new);
    let busy = ui.research.read().busy.clone();
    let has_types = s.app.has_research_types();
    let (s1, s2, s3, s4) = (s.clone(), s.clone(), s.clone(), s.clone());
    let go_file = move || {
        let p = path.peek().trim().to_owned();
        let text = pasted.peek().clone();
        let from = if !text.trim().is_empty() {
            let name = if text.trim_start().starts_with(['[', '{']) {
                "pasted.json"
            } else {
                "pasted.bib"
            };
            monk_app::research::ImportFrom::Text {
                name: name.into(),
                text,
            }
        } else if p.is_empty() {
            return ui.toast("Give a file, or paste the bibliography.", true);
        } else {
            monk_app::research::ImportFrom::File(expand_home(&p))
        };
        act::import(&s1, ui, from);
    };
    let go_lookup = move || {
        let raw = id.peek().trim().to_owned();
        if raw.is_empty() {
            return ui.toast("Paste a DOI, arXiv id, PubMed id or ISBN.", true);
        }
        act::lookup(&s3, ui, raw);
    };
    rsx! {
        div { class: "import", role: "dialog", "aria-label": "Add sources",
            div { class: "modal-title", "Add sources" }
            if !has_types {
                div { class: "import-hint",
                    span { "This vault has no research types yet: sources are written as Source notes either way. " }
                    button { class: "link-button", onclick: move |_| act::add_types(&s4, ui), "Add the research types" }
                }
            }
            div { class: "segmented", role: "tablist",
                for (t, label) in [(ImportTab::File, "File or paste"), (ImportTab::Zotero, "Zotero"), (ImportTab::Lookup, "By identifier")] {
                    button {
                        key: "{label}",
                        role: "tab",
                        class: if tab() == t { "on" } else { "" },
                        "aria-selected": "{tab() == t}",
                        onclick: move |_| tab.set(t),
                        "{label}"
                    }
                }
            }
            match tab() {
                ImportTab::File => rsx! {
                    p { class: "muted", "BibTeX, BibLaTeX (.bib) or CSL-JSON (.json), as Zotero, Mendeley, JabRef and Paperpile export them. Each entry becomes a Source note; a work the vault has (same citekey, DOI, arXiv id, PubMed id or ISBN) only gets the properties it leaves empty." }
                    input {
                        class: "modal-input",
                        r#type: "text",
                        placeholder: "Path to the file, e.g. ~/Documents/library.bib",
                        "aria-label": "Bibliography file",
                        oninput: move |e| path.set(e.value()),
                        onkeydown: {
                            let go = go_file.clone();
                            move |e: KeyboardEvent| if e.key() == Key::Enter { go() }
                        },
                    }
                    textarea {
                        class: "import-paste",
                        placeholder: "...or paste entries here",
                        "aria-label": "Pasted bibliography",
                        rows: "6",
                        oninput: move |e| pasted.set(e.value()),
                    }
                    div { class: "actions",
                        button { onclick: move |_| { let mut m = ui.modal; m.set(Modal::None); }, "Close" }
                        button { class: "primary", disabled: busy.is_some(), onclick: {
                            let go = go_file.clone();
                            move |_| go()
                        }, "Read and review" }
                    }
                },
                ImportTab::Zotero => rsx! {
                    p { class: "muted", "Zotero must be running with the Better BibTeX add-on. Monk asks it on this machine only (127.0.0.1:23119); nothing leaves the computer. Leave the collection empty for the whole library." }
                    input {
                        class: "modal-input",
                        r#type: "text",
                        placeholder: "Collection path, e.g. Thesis/Chapter 2 (optional)",
                        "aria-label": "Zotero collection",
                        oninput: move |e| collection.set(e.value()),
                    }
                    div { class: "actions",
                        button { onclick: move |_| { let mut m = ui.modal; m.set(Modal::None); }, "Close" }
                        button {
                            class: "primary",
                            disabled: busy.is_some(),
                            onclick: move |_| {
                                let c = collection.peek().trim().to_owned();
                                act::import(&s2, ui, monk_app::research::ImportFrom::Zotero { collection: (!c.is_empty()).then_some(c) });
                            },
                            "Ask Zotero"
                        }
                    }
                },
                ImportTab::Lookup => rsx! {
                    p { class: "muted", "A DOI, an arXiv id, a PubMed id or an ISBN, or a link to one. Only the identifier is sent (to doi.org, NCBI or Open Library); the answer is kept in .monk/cache/ so asking again stays offline." }
                    input {
                        class: "modal-input",
                        r#type: "text",
                        placeholder: "10.1038/nature12373, arXiv:1706.03762, PMID 23831764...",
                        "aria-label": "Identifier",
                        onmounted: move |e| async move { _ = e.set_focus(true).await; },
                        oninput: move |e| id.set(e.value()),
                        onkeydown: {
                            let go = go_lookup.clone();
                            move |e: KeyboardEvent| if e.key() == Key::Enter { go() }
                        },
                    }
                    if let Some(kind) = monk_app::research::model::ident::detect(&id()).map(|(k, _)| k) {
                        p { class: "ok-text", "Looks like a {kind.label()} id." }
                    }
                    div { class: "actions",
                        button { onclick: move |_| { let mut m = ui.modal; m.set(Modal::None); }, "Close" }
                        button { class: "primary", disabled: busy.is_some(), onclick: {
                            let go = go_lookup.clone();
                            move |_| go()
                        }, "Look up" }
                    }
                },
            }
            if let Some(b) = busy {
                p { class: "busy", role: "status", "{b}" }
            }
        }
    }
}

/// `~/x` as a path in the home folder.
fn expand_home(p: &str) -> std::path::PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .map_or_else(|| std::path::PathBuf::from(p), |h| h.join(rest)),
        None => std::path::PathBuf::from(p),
    }
}

/// Links to a work's pages: `DOI 10.1/x`, `arXiv 1706.03762`.
#[component]
pub(crate) fn IdLinks(ids: Vec<(IdKind, String)>) -> Element {
    rsx! {
        span { class: "id-links",
            for (kind, id) in ids {
                {
                    let url = kind.url(&id);
                    rsx! {
                        button {
                            key: "{kind}",
                            class: "id-link",
                            title: "Open {url} in the browser",
                            onclick: move |_| { _ = crate::open::external(&url); },
                            span { class: "id-kind", "{kind.label()}" }
                            " {id}"
                        }
                    }
                }
            }
        }
    }
}

/// A clickable note title.
#[component]
pub(crate) fn NoteLink(path: String, title: String, #[props(default)] class: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let class = if class.is_empty() {
        "note-link".to_owned()
    } else {
        format!("note-link {class}")
    };
    rsx! {
        button {
            class,
            title: "{path}",
            onclick: move |e| {
                let m = e.modifiers();
                if m.ctrl() || m.meta() {
                    actions::open_in_tab(&s, ui, &path);
                } else {
                    actions::open(&s, ui, &path);
                }
            },
            "{title}"
        }
    }
}

/// The Research pane: the open note's place in the research graph.
#[component]
pub(crate) fn ResearchPane() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let Some(path) = ui.view.read().path().map(str::to_owned) else {
        return rsx! {
            div { class: "research-pane",
                p { class: "muted", "Open a note to see its sources, evidence and concepts." }
                ResearchLinks {}
            }
        };
    };
    let ty = s
        .app
        .with_corpus(|c| c.index_of(&path).and_then(|i| c.notes[i].note_type.clone()))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let body = match ty.as_str() {
        "source" => rsx! { SourcePane { key: "{path}", path: path.clone() } },
        "claim" | "hypothesis" => {
            rsx! { crate::ui::claims::ClaimPane { key: "{path}", path: path.clone() } }
        }
        "evidence" | "result" => {
            rsx! { crate::ui::claims::EvidencePane { key: "{path}", path: path.clone() } }
        }
        "question" => {
            rsx! { crate::ui::claims::QuestionPane { key: "{path}", path: path.clone() } }
        }
        "concept" | "field" => {
            rsx! { crate::ui::bridges::ConceptPane { key: "{path}", path: path.clone() } }
        }
        _ => rsx! {},
    };
    rsx! {
        div { class: "research-pane",
            {body}
            Citations { path }
            ResearchLinks {}
        }
    }
}

/// Buttons to the research views.
#[component]
fn ResearchLinks() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let (s1, s2, s3) = (s.clone(), s.clone(), s.clone());
    rsx! {
        div { class: "research-links",
            button { class: "link-button", onclick: move |_| act::open_tab(&s1, ui, ResearchTab::Library), "Library" }
            button { class: "link-button", onclick: move |_| act::open_tab(&s2, ui, ResearchTab::Claims), "Claims and evidence" }
            button { class: "link-button", onclick: move |_| act::open_tab(&s3, ui, ResearchTab::Bridges), "Bridges" }
        }
    }
}

/// A citation as the pane lists it: `(key as written, source path,
/// short label, locator)`.
type CiteRow = (String, Option<String>, Option<String>, Option<String>);

/// The citations written in note `path` (`[@key]`), each resolved or not.
#[component]
fn Citations(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let cites: Vec<CiteRow> = s.app.with_corpus(|c| {
        let Some(i) = c.index_of(&path) else {
            return Vec::new();
        };
        c.out(i)
            .filter(|e| e.via.is_none() && e.target.starts_with('@'))
            .map(|e| {
                let to = e.to.map(|t| c.notes[t]);
                (
                    e.target.clone(),
                    to.map(|n| n.path.clone()),
                    to.map(|n| monk_app::research::model::Reference::from_note(n).short()),
                    e.locator.clone(),
                )
            })
            .collect()
    });
    if cites.is_empty() {
        return rsx! {};
    }
    let missing = cites.iter().filter(|c| c.1.is_none()).count();
    rsx! {
        section { class: "rp-section",
            h3 { "Citations in this note ({cites.len()})" }
            if missing > 0 {
                p { class: "warning", "{missing} cite a key no note has. Add the source with Add sources, or give a note that citekey." }
            }
            ul { class: "rp-list",
                for (i, (key, path, short, locator)) in cites.into_iter().enumerate() {
                    li { key: "{i}",
                        match path {
                            Some(p) => rsx! { NoteLink { path: p, title: short.unwrap_or_default() } },
                            None => rsx! {
                                span { class: "cite-missing", "{key}" }
                                button {
                                    class: "link-button",
                                    onclick: move |_| { let mut m = ui.modal; m.set(Modal::Import(ImportTab::Lookup)); },
                                    "Add..."
                                }
                            },
                        }
                        if let Some(l) = locator {
                            span { class: "muted", " {l}" }
                        }
                    }
                }
            }
        }
    }
}

/// A source note: its record, who cites it, what it cites.
#[component]
fn SourcePane(path: String) -> Element {
    let s = use_context::<Session>();
    let lib = s.app.library();
    let Some(src) = lib.get(&path).cloned() else {
        return rsx! {};
    };
    rsx! {
        SourceDetail { src }
    }
}

/// What the library and the pane show about one source.
#[component]
pub(crate) fn SourceDetail(src: monk_app::research::model::library::Source) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let r = src.reference.clone();
    let authors = r
        .authors
        .iter()
        .map(|a| a.display())
        .collect::<Vec<_>>()
        .join(", ");
    let has_id = !r.ids.is_empty();
    let has_doi = r.id(IdKind::Doi).is_some();
    let busy = ui.research.read().busy.clone();
    let (p1, p2) = (src.path.clone(), src.path.clone());
    let (s1, s2) = (s.clone(), s.clone());
    let year = r.year.map(|y| y.to_string()).unwrap_or_default();
    let venue = r.venue.clone().unwrap_or_default();
    let used: Vec<_> = src
        .cited_by
        .iter()
        .filter(|c| {
            c.note_type
                .as_deref()
                .is_some_and(|t| !t.eq_ignore_ascii_case("Source"))
        })
        .cloned()
        .collect();
    let mentions: Vec<_> = src
        .cited_by
        .iter()
        .filter(|c| c.note_type.is_none() || c.via.is_none())
        .filter(|c| !used.contains(c))
        .cloned()
        .collect();
    rsx! {
        section { class: "rp-section source-detail",
            div { class: "rp-kind", span { class: "badge", "{r.kind}" } if !src.status.is_empty() { span { class: "badge accent", "{src.status}" } } }
            h3 { class: "rp-title", "{src.title}" }
            if !authors.is_empty() { p { class: "rp-authors", "{authors}" } }
            p { class: "muted", "{year}" if !venue.is_empty() { " \u{00b7} {venue}" } }
            if let Some(k) = r.citekey.clone() {
                p { class: "rp-key", span { class: "mono", "[@{k}]" } }
            }
            IdLinks { ids: r.ids.clone() }
            div { class: "rp-actions",
                button {
                    disabled: !has_id || busy.is_some(),
                    title: if has_id { "Look its identifier up and fill the properties it leaves empty (goes online)" } else { "It has no DOI, arXiv id, PubMed id or ISBN" },
                    onclick: move |_| act::fill_metadata(&s1, ui, p1.clone()),
                    "Fill in metadata"
                }
                button {
                    disabled: !has_doi || busy.is_some(),
                    title: if has_doi { "Ask OpenAlex what it cites, and link the ones in the vault (goes online)" } else { "It has no DOI" },
                    onclick: move |_| act::fetch_references(&s2, ui, p2.clone()),
                    "Link its references"
                }
            }
            if !src.fields.is_empty() {
                p { class: "rp-fields", for f in src.fields.iter() { span { key: "{f}", class: "tag", "{f}" } } }
            }
        }
        section { class: "rp-section",
            h3 { "Used by ({used.len()})" }
            if used.is_empty() { p { class: "muted", "No claim, evidence or other research note names it as a source yet." } }
            ul { class: "rp-list",
                for (i, c) in used.into_iter().enumerate() {
                    li { key: "{i}",
                        span { class: "badge", "{c.note_type.clone().unwrap_or_default()}" }
                        " "
                        NoteLink { path: c.path.clone(), title: c.title.clone() }
                        if let Some(l) = c.locator.clone() { span { class: "muted", " {l}" } }
                    }
                }
            }
        }
        section { class: "rp-section",
            h3 { "Cited in ({mentions.len()})" }
            ul { class: "rp-list",
                for (i, c) in mentions.into_iter().enumerate() {
                    li { key: "{i}",
                        NoteLink { path: c.path.clone(), title: c.title.clone() }
                        if let Some(l) = c.locator.clone() { span { class: "muted", " {l}" } }
                        if let Some(line) = c.line.clone() { div { class: "rp-context", "{line}" } }
                    }
                }
            }
        }
        if !src.cites.is_empty() {
            section { class: "rp-section",
                h3 { "Cites ({src.cites.len()})" }
                ul { class: "rp-list",
                    for p in src.cites.iter() {
                        li { key: "{p}", NoteLink { path: p.clone(), title: title_of(p) } }
                    }
                }
            }
        }
    }
}

/// A path's file name without `.md`.
pub(crate) fn title_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name).to_owned()
}
