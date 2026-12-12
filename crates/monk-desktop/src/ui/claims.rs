//! Claims and evidence (docs/research.md): every claim and hypothesis with
//! the weight of evidence for and against it, the questions and what
//! answers them, hypotheses on a board by status, and the contradictions
//! the vault holds. The Research pane shows the same for the open note.
//!
//! The analysis is `monk_research::discourse`, read through `monk-app`;
//! new notes ("+ Evidence for") are plans reviewed before they are
//! written, and "Ask the agent" only fills in the agent's question box.

use dioxus::prelude::*;
use monk_app::research::model::discourse::{
    Balance, Contradiction, Flag, HYPOTHESIS_STATUS, Question, Standing, Step, Weighed,
};

use crate::actions::research as act;
use crate::session::Session;
use crate::state::{ClaimFilter, ClaimsTab, Ui};
use crate::ui::research::NoteLink;

/// What "Ask the agent to check" puts in the agent's box.
const CHECK_PROMPT: &str = "Check the claims in this vault. For each claim or hypothesis that is contested, overconfident or unsupported, read its evidence and sources and say what you would change: its confidence or status, evidence that is missing, or a contradiction to resolve. Propose any edit as a write for me to review.";

#[component]
pub fn ClaimsView() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let st = ui.research.read().clone();
    let claims = s.app.claims();
    let questions = s.app.questions();
    let contradictions = s.app.contradictions();
    let n_claims = claims.iter().filter(|b| is(b, "claim")).count();
    let n_hyp = claims.len() - n_claims;
    let open_q = questions
        .iter()
        .filter(|q| q.standing == Standing::Open)
        .count();
    let counts = [n_claims, questions.len(), n_hyp, contradictions.open.len()];
    let mut r = ui.research;
    rsx! {
        div { class: "research-view claims",
            header { class: "rv-head",
                div {
                    h1 { class: "note-title", "Claims and evidence" }
                    p { class: "muted rv-stats",
                        "{n_claims} claims \u{b7} {n_hyp} hypotheses \u{b7} {open_q} open questions \u{b7} {contradictions.open.len()} contradictions"
                    }
                }
                div { class: "rv-actions",
                    NewNote { label: "New claim...", type_name: "Claim", prop: "", target: "" }
                    button {
                        title: "Fills in the agent's question box; you send it. The agent's edits wait for your approval.",
                        onclick: move |_| act::ask_agent(ui, CHECK_PROMPT.to_owned()),
                        "Ask the agent to check..."
                    }
                }
            }
            div { class: "segmented", role: "tablist", "aria-label": "Claims and evidence",
                for (i, (tab, label)) in ClaimsTab::ALL.iter().copied().enumerate() {
                    button {
                        key: "{label}",
                        role: "tab",
                        class: if st.claims_tab == tab { "on" } else { "" },
                        "aria-selected": "{st.claims_tab == tab}",
                        onclick: move |_| r.write().claims_tab = tab,
                        "{label} "
                        span { class: "muted", "{counts[i]}" }
                    }
                }
            }
            match st.claims_tab {
                ClaimsTab::Claims => rsx! { ClaimsPage { claims: claims.clone() } },
                ClaimsTab::Questions => rsx! { QuestionsPage { questions } },
                ClaimsTab::Hypotheses => rsx! {
                    HypothesesPage { hypotheses: claims.into_iter().filter(|b| is(b, "hypothesis")).collect::<Vec<_>>() }
                },
                ClaimsTab::Contradictions => rsx! {
                    ContradictionsPage { open: contradictions.open, dismissed: contradictions.dismissed }
                },
            }
        }
    }
}

fn is(b: &Balance, ty: &str) -> bool {
    b.note
        .note_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case(ty))
}

/// The claims list's filter applied.
fn filtered<'a>(claims: &'a [Balance], f: &ClaimFilter) -> Vec<&'a Balance> {
    let words: Vec<String> = f.text.split_whitespace().map(str::to_lowercase).collect();
    claims
        .iter()
        .filter(|b| f.hypotheses || is(b, "claim"))
        .filter(|b| {
            let t = b.note.title.to_lowercase();
            words.iter().all(|w| t.contains(w))
        })
        .filter(|b| f.field.is_empty() || b.fields.contains(&f.field))
        .filter(|b| {
            f.confidence.is_empty()
                || b.confidence
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&f.confidence))
        })
        .filter(|b| f.flag.is_none_or(|fl| b.flags.contains(&fl)))
        .collect()
}

#[component]
fn ClaimsPage(claims: Vec<Balance>) -> Element {
    let ui = use_context::<Ui>();
    let st = ui.research.read().clone();
    let f = st.claims.clone();
    let mut fields: Vec<String> = claims.iter().flat_map(|b| b.fields.clone()).collect();
    fields.sort();
    fields.dedup();
    let shown = filtered(&claims, &f);
    let focus = st
        .claim_focus
        .clone()
        .filter(|p| claims.iter().any(|b| b.note.path == *p));
    let mut r = ui.research;
    rsx! {
        div { class: "rv-filters", role: "search",
            input {
                class: "rv-search",
                r#type: "search",
                placeholder: "Filter claims",
                "aria-label": "Filter claims by title",
                initial_value: "{f.text}",
                oninput: move |e| r.write().claims.text = e.value(),
            }
            select {
                "aria-label": "Field",
                onchange: move |e| r.write().claims.field = e.value(),
                option { value: "", selected: f.field.is_empty(), "Any field" }
                for x in fields {
                    option { key: "{x}", value: "{x}", selected: f.field == x, "{x}" }
                }
            }
            select {
                "aria-label": "Confidence",
                onchange: move |e| r.write().claims.confidence = e.value(),
                option { value: "", selected: f.confidence.is_empty(), "Any confidence" }
                for c in ["high", "medium", "low"] {
                    option { key: "{c}", value: "{c}", selected: f.confidence == c, "{c}" }
                }
            }
            select {
                "aria-label": "Flag",
                onchange: move |e| {
                    let v = e.value();
                    r.write().claims.flag = Flag::ALL.iter().copied().find(|x| x.label() == v);
                },
                option { value: "", selected: f.flag.is_none(), "Any flag" }
                for x in Flag::ALL {
                    option { key: "{x.label()}", value: "{x.label()}", selected: f.flag == Some(x), "{x.label()}" }
                }
            }
            label { class: "muted",
                input {
                    r#type: "checkbox",
                    checked: f.hypotheses,
                    onchange: move |e| r.write().claims.hypotheses = e.checked(),
                }
                " Hypotheses too"
            }
        }
        div { class: "rv-body",
            div { class: "rv-main",
                if claims.is_empty() {
                    div { class: "rv-empty",
                        p { "No claims yet. A claim is one statement you can be wrong about; evidence links to it with supports or opposes." }
                    }
                } else if shown.is_empty() {
                    p { class: "muted", "No claim matches." }
                }
                ul { class: "claim-list", role: "list",
                    for b in shown {
                        {
                            let path = b.note.path.clone();
                            let on = focus.as_deref() == Some(b.note.path.as_str());
                            rsx! {
                                li {
                                    key: "{b.note.path}",
                                    class: if on { "claim-row focus" } else { "claim-row" },
                                    onclick: move |_| r.write().claim_focus = Some(path.clone()),
                                    div { class: "claim-title",
                                        NoteLink { path: b.note.path.clone(), title: b.note.title.clone() }
                                        if let Some(c) = b.confidence.clone() { span { class: "badge", "{c}" } }
                                        if let Some(c) = b.status.clone() { span { class: "badge accent", "{c}" } }
                                    }
                                    BalanceBar { pro: b.for_weight(), con: b.against_weight() }
                                    Flags { flags: b.flags.clone() }
                                }
                            }
                        }
                    }
                }
            }
            aside { class: "rv-side", "aria-label": "Selected claim",
                match focus {
                    Some(p) => rsx! { ClaimDetail { key: "{p}", path: p.clone(), compact: false } },
                    None => rsx! { p { class: "muted", "Pick a claim to see the evidence for and against it, and where it comes from." } },
                }
            }
        }
    }
}

/// For against against, as a bar and numbers: "+5 / -2".
#[component]
fn BalanceBar(pro: u32, con: u32) -> Element {
    let total = (pro + con).max(1);
    let wf = pro * 100 / total;
    let wa = con * 100 / total;
    let net = i64::from(pro) - i64::from(con);
    let label = format!("{pro} for, {con} against");
    let sign = if net > 0 { "+" } else { "" };
    rsx! {
        span { class: "balance", title: "{label}", "aria-label": "{label}",
            span { class: "bbar",
                if pro + con == 0 {
                    span { class: "bnone" }
                } else {
                    span { class: "bfor", style: "width: {wf}%" }
                    span { class: "bagainst", style: "width: {wa}%" }
                }
            }
            span { class: if net > 0 { "bnet pos" } else if net < 0 { "bnet neg" } else { "bnet" }, "{sign}{net}" }
        }
    }
}

#[component]
fn Flags(flags: Vec<Flag>) -> Element {
    rsx! {
        span { class: "flags",
            for f in flags {
                span { key: "{f.label()}", class: "chip warn flag", title: "{f.explain()}", "{f.label()}" }
            }
        }
    }
}

/// A button that opens a title field and plans a new `type_name` note
/// linked to `target` through `prop` (none when `prop` is empty).
#[component]
pub(crate) fn NewNote(label: String, type_name: String, prop: String, target: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut open = use_signal(|| false);
    let mut title = use_signal(String::new);
    if !open() {
        return rsx! {
            button { class: "link-button new-note", onclick: move |_| open.set(true), "{label}" }
        };
    }
    let go = move || {
        let t = title.peek().clone();
        open.set(false);
        if prop.is_empty() {
            match s.app.plan_research_note(&type_name, &t, &[]) {
                Ok(plan) => act::review(ui, plan),
                Err(e) => ui.error(e.to_string()),
            }
        } else {
            act::new_linked(&s, ui, &type_name, &t, &prop, &target);
        }
    };
    let mut go_key = go.clone();
    let mut go_click = go;
    rsx! {
        span { class: "inline-form",
            input {
                placeholder: "Title",
                "aria-label": "Title of the new note",
                autofocus: true,
                initial_value: "",
                oninput: move |e| title.set(e.value()),
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        go_key();
                    } else if e.key() == Key::Escape {
                        open.set(false);
                    }
                },
            }
            button { class: "primary", onclick: move |_| go_click(), "Review" }
            button { class: "link-button", onclick: move |_| open.set(false), "Cancel" }
        }
    }
}

/// One claim or hypothesis: its evidence both ways, what it answers, its
/// sources and where it comes from.
#[component]
pub(crate) fn ClaimDetail(path: String, compact: bool) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let Some(b) = s.app.balance_of(&path) else {
        return rsx! {};
    };
    let tree = s.app.provenance(&path);
    rsx! {
        section { class: "rp-section claim-detail",
            if !compact {
                h3 { class: "rp-title", "{b.note.title}" }
            }
            div { class: "rp-kind",
                if let Some(t) = b.note.note_type.clone() { span { class: "badge", "{t}" } }
                if let Some(c) = b.confidence.clone() { span { class: "badge", "confidence: {c}" } }
                if let Some(c) = b.status.clone() { span { class: "badge accent", "{c}" } }
            }
            BalanceBar { pro: b.for_weight(), con: b.against_weight() }
            for f in b.flags.iter() {
                p { key: "{f.label()}", class: "warning flag-why", "{f.explain()}" }
            }
        }
        div { class: "sides",
            section { class: "rp-section side for",
                h4 { "For ({b.support.len()})" }
                EvidenceList { items: b.support.clone() }
                NewNote { label: "+ Evidence for", type_name: "Evidence", prop: "supports", target: path.clone() }
            }
            section { class: "rp-section side against",
                h4 { "Against ({b.opposition.len()})" }
                EvidenceList { items: b.opposition.clone() }
                NewNote { label: "+ Evidence against", type_name: "Evidence", prop: "opposes", target: path.clone() }
            }
        }
        if !b.answers.is_empty() {
            section { class: "rp-section",
                h4 { "Answers" }
                ul { class: "rp-list",
                    for q in b.answers.iter() {
                        li { key: "{q.path}", NoteLink { path: q.path.clone(), title: q.title.clone() } }
                    }
                }
            }
        }
        if !b.sources.is_empty() {
            section { class: "rp-section",
                h4 { "Sources" }
                ul { class: "rp-list",
                    for q in b.sources.iter() {
                        li { key: "{q.path}", NoteLink { path: q.path.clone(), title: q.title.clone() } }
                    }
                }
            }
        }
        if let Some(t) = tree && !t.children.is_empty() {
            details { class: "rp-section provenance", open: !compact,
                summary { h4 { "Provenance" } }
                ul { class: "prov", ProvenanceStep { step: t, root: true } }
            }
        }
    }
}

#[component]
fn EvidenceList(items: Vec<Weighed>) -> Element {
    if items.is_empty() {
        return rsx! { p { class: "muted", "None yet." } };
    }
    rsx! {
        ul { class: "rp-list evidence",
            for w in items {
                li { key: "{w.note.path}",
                    NoteLink { path: w.note.path.clone(), title: w.note.title.clone() }
                    " "
                    span { class: "badge strength {w.strength.label()}", "{w.strength.label()}" }
                    if let Some(p) = w.page.clone() { span { class: "muted", " p. {p.trim_start_matches(\"p. \")}" } }
                    if !w.sources.is_empty() {
                        div { class: "muted",
                            for (i, src) in w.sources.iter().enumerate() {
                                span { key: "{src.path}",
                                    if i > 0 { "; " }
                                    NoteLink { path: src.path.clone(), title: src.title.clone() }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ProvenanceStep(step: Step, root: bool) -> Element {
    let kind = step.note.note_type.clone().unwrap_or_default();
    let body = rsx! {
        if !step.how.is_empty() { span { class: "prov-how muted", "{step.how} " } }
        NoteLink { path: step.note.path.clone(), title: step.note.title.clone() }
        if !kind.is_empty() { span { class: "badge", "{kind}" } }
        if step.repeat { span { class: "muted", " (above)" } }
    };
    if root {
        return rsx! {
            for c in step.children {
                ProvenanceStep { key: "{c.how}{c.note.path}", step: c.clone(), root: false }
            }
        };
    }
    rsx! {
        li {
            {body}
            if !step.children.is_empty() {
                ul {
                    for c in step.children {
                        ProvenanceStep { key: "{c.how}{c.note.path}", step: c.clone(), root: false }
                    }
                }
            }
        }
    }
}

#[component]
fn QuestionsPage(questions: Vec<Question>) -> Element {
    if questions.is_empty() {
        return rsx! {
            div { class: "rv-empty",
                p { "No questions yet. A question note gathers the claims, hypotheses and experiments that answer it." }
                NewNote { label: "New question...", type_name: "Question", prop: "", target: "" }
            }
        };
    }
    rsx! {
        div { class: "board research-board",
            for col in Standing::ALL {
                {
                    let cards: Vec<&Question> = questions.iter().filter(|q| q.standing == col).collect();
                    rsx! {
                        div { key: "{col.label()}", class: "board-column {col.label().to_lowercase()}",
                            div { class: "board-title", "{col.label()} " span { class: "muted", "{cards.len()}" } }
                            for q in cards {
                                div { key: "{q.note.path}", class: "card question-card",
                                    div { class: "card-title", NoteLink { path: q.note.path.clone(), title: q.note.title.clone() } }
                                    if !q.fields.is_empty() {
                                        div { class: "card-field muted", "{q.fields.join(\", \")}" }
                                    }
                                    for (a, net) in q.answers.iter() {
                                        div { key: "{a.path}", class: "card-field",
                                            span { class: "muted", "{a.note_type.clone().unwrap_or_default()} " }
                                            NoteLink { path: a.path.clone(), title: a.title.clone() }
                                            span { class: if *net > 0 { "bnet pos" } else if *net < 0 { "bnet neg" } else { "bnet" }, " {net:+}" }
                                        }
                                    }
                                    NewNote { label: "+ Claim answering it", type_name: "Claim", prop: "answers", target: q.note.path.clone() }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn HypothesesPage(hypotheses: Vec<Balance>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut dragged = use_signal(|| None::<String>);
    if hypotheses.is_empty() {
        return rsx! {
            div { class: "rv-empty",
                p { "No hypotheses yet. A hypothesis moves from proposed to testing to supported or refuted; drag its card to change its status." }
                NewNote { label: "New hypothesis...", type_name: "Hypothesis", prop: "", target: "" }
            }
        };
    }
    let mut columns: Vec<String> = HYPOTHESIS_STATUS.iter().map(|s| (*s).to_owned()).collect();
    for h in &hypotheses {
        let st = h.status.clone().unwrap_or_default().to_lowercase();
        if !columns.contains(&st) {
            columns.push(st);
        }
    }
    rsx! {
        p { class: "muted", "Drag a card to change its status. A card that says supported or refuted against its evidence is marked." }
        div { class: "board research-board",
            for col in columns {
                {
                    let cards: Vec<&Balance> = hypotheses
                        .iter()
                        .filter(|h| h.status.clone().unwrap_or_default().eq_ignore_ascii_case(&col))
                        .collect();
                    let (s, status) = (s.clone(), col.clone());
                    let title = if col.is_empty() { "no status".to_owned() } else { col.clone() };
                    rsx! {
                        div {
                            key: "{col}",
                            class: "board-column",
                            ondragover: move |e| e.prevent_default(),
                            ondrop: move |e| {
                                e.prevent_default();
                                if let Some(path) = dragged.take() && !status.is_empty() {
                                    act::set_hypothesis_status(&s, ui, &path, &status);
                                }
                            },
                            div { class: "board-title", "{title} " span { class: "muted", "{cards.len()}" } }
                            for h in cards {
                                {
                                    let path = h.note.path.clone();
                                    let against = match h.status.as_deref().map(str::to_lowercase).as_deref() {
                                        Some("supported") => h.against_weight() > h.for_weight(),
                                        Some("refuted") => h.for_weight() > h.against_weight(),
                                        _ => false,
                                    };
                                    rsx! {
                                        div {
                                            key: "{h.note.path}",
                                            class: if against { "card hyp-card against" } else { "card hyp-card" },
                                            draggable: "true",
                                            ondragstart: move |_| dragged.set(Some(path.clone())),
                                            div { class: "card-title", NoteLink { path: h.note.path.clone(), title: h.note.title.clone() } }
                                            BalanceBar { pro: h.for_weight(), con: h.against_weight() }
                                            if against {
                                                div { class: "card-field warning", "Its status goes against the evidence." }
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

#[component]
fn ContradictionsPage(open: Vec<Contradiction>, dismissed: Vec<Contradiction>) -> Element {
    let ui = use_context::<Ui>();
    let show = ui.research.read().show_dismissed;
    let mut r = ui.research;
    rsx! {
        div { class: "rv-filters",
            span { class: "muted", "Found by reading which notes support and oppose which. Dismiss what you have looked at; it stays dismissed while the same notes disagree the same way." }
            label { class: "muted",
                input {
                    r#type: "checkbox",
                    checked: show,
                    onchange: move |e| r.write().show_dismissed = e.checked(),
                }
                " Show dismissed ({dismissed.len()})"
            }
        }
        if open.is_empty() && (!show || dismissed.is_empty()) {
            p { class: "ok-text", "No contradictions: nothing both supports and opposes the same note." }
        }
        ul { class: "contradictions", role: "list",
            for c in open {
                ContradictionRow { key: "{c.key()}", c: c.clone(), dismissed: false }
            }
            if show {
                for c in dismissed {
                    ContradictionRow { key: "{c.key()}", c: c.clone(), dismissed: true }
                }
            }
        }
    }
}

#[component]
fn ContradictionRow(c: Contradiction, dismissed: bool) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let key = c.key();
    let pct = (c.severity * 100.0).round() as u32;
    let target = c.target.path.clone();
    let prompt = format!(
        "Look at the contradiction around \"{}\" ({}): {} Read the notes on each side and their sources, and say how it should be resolved. Propose any edit as a write for me to review.",
        c.target.title,
        c.kind.label(),
        c.why
    );
    rsx! {
        li { class: if dismissed { "contradiction dismissed" } else { "contradiction" },
            div { class: "c-head",
                span { class: "badge", "{c.kind.label()}" }
                NoteLink { path: c.target.path.clone(), title: c.target.title.clone(), class: "c-target" }
                span { class: "severity", title: "How much it matters", "aria-label": "Severity {pct} of 100",
                    span { class: "sbar", span { class: "sfill", style: "width: {pct}%" } }
                }
            }
            p { class: "c-why", "{c.why}" }
            if !c.notes.is_empty() {
                p { class: "c-notes muted",
                    for (i, n) in c.notes.iter().enumerate() {
                        span { key: "{n.path}",
                            if i > 0 { " \u{b7} " }
                            NoteLink { path: n.path.clone(), title: n.title.clone() }
                        }
                    }
                }
            }
            div { class: "rp-actions",
                button { onclick: move |_| crate::actions::open(&s, ui, &target), "Open" }
                button {
                    class: "link-button",
                    title: "Fills in the agent's question box; you send it",
                    onclick: move |_| act::ask_agent(ui, prompt.clone()),
                    "Ask the agent..."
                }
                {
                    let s = use_context::<Session>();
                    rsx! {
                        button {
                            class: "link-button",
                            onclick: move |_| act::dismiss_contradiction(&s, ui, &key, !dismissed),
                            if dismissed { "Bring back" } else { "Dismiss" }
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------ the Research pane

/// The Research pane for a claim or hypothesis.
#[component]
pub(crate) fn ClaimPane(path: String) -> Element {
    rsx! { ClaimDetail { path, compact: true } }
}

/// The Research pane for evidence or a result: what it bears on.
#[component]
pub(crate) fn EvidencePane(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    use monk_app::research::model::Corpus;
    use monk_vault::Relation;
    let rows = s.app.with_corpus(|c: &Corpus<'_>| {
        let i = c.index_of(&path)?;
        let side = |rel: Relation| -> Vec<(String, String, u32, u32)> {
            c.targets(i, rel)
                .into_iter()
                .map(|t| {
                    let b = monk_app::research::model::discourse::balance(c, t);
                    (
                        c.notes[t].path.clone(),
                        c.notes[t].title.clone(),
                        b.for_weight(),
                        b.against_weight(),
                    )
                })
                .collect()
        };
        let named = |rel: Relation| -> Vec<(String, String)> {
            c.targets(i, rel)
                .into_iter()
                .map(|t| (c.notes[t].path.clone(), c.notes[t].title.clone()))
                .collect()
        };
        Some((
            side(Relation::Supports),
            side(Relation::Opposes),
            named(Relation::Cites),
            named(Relation::DerivedFrom),
            c.text(i, "strength"),
            c.text(i, "page"),
        ))
    });
    let Some((pro, con, cites, derived, strength, page)) = rows else {
        return rsx! {};
    };
    rsx! {
        section { class: "rp-section",
            div { class: "rp-kind",
                if let Some(x) = strength { span { class: "badge", "strength: {x}" } }
                if let Some(x) = page { span { class: "badge", "p. {x}" } }
            }
            if pro.is_empty() && con.is_empty() {
                p { class: "warning", "It supports and opposes nothing yet: add a claim under supports or opposes." }
            }
        }
        for (label, list) in [("Supports", pro), ("Opposes", con)] {
            if !list.is_empty() {
                section { key: "{label}", class: "rp-section",
                    h4 { "{label}" }
                    ul { class: "rp-list",
                        for (p, t, f, a) in list {
                            li { key: "{p}",
                                NoteLink { path: p.clone(), title: t.clone() }
                                BalanceBar { pro: f, con: a }
                            }
                        }
                    }
                }
            }
        }
        for (label, list) in [("Sources", cites), ("Derived from", derived)] {
            if !list.is_empty() {
                section { key: "{label}", class: "rp-section",
                    h4 { "{label}" }
                    ul { class: "rp-list",
                        for (p, t) in list {
                            li { key: "{p}", NoteLink { path: p.clone(), title: t.clone() } }
                        }
                    }
                }
            }
        }
    }
}

/// The Research pane for a question: what answers it.
#[component]
pub(crate) fn QuestionPane(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let Some(q) = s.app.question_of(&path) else {
        return rsx! {};
    };
    rsx! {
        section { class: "rp-section",
            div { class: "rp-kind", span { class: "badge accent", "{q.standing.label()}" } }
            h4 { "Answered by ({q.answers.len()})" }
            if q.answers.is_empty() {
                p { class: "muted", "Nothing answers it yet." }
            }
            ul { class: "rp-list",
                for (a, net) in q.answers.iter() {
                    li { key: "{a.path}",
                        span { class: "muted", "{a.note_type.clone().unwrap_or_default()} " }
                        NoteLink { path: a.path.clone(), title: a.title.clone() }
                        span { class: if *net > 0 { "bnet pos" } else if *net < 0 { "bnet neg" } else { "bnet" }, " {net:+}" }
                    }
                }
            }
            div { class: "rp-actions",
                NewNote { label: "+ Claim answering it", type_name: "Claim", prop: "answers", target: path.clone() }
                NewNote { label: "+ Hypothesis", type_name: "Hypothesis", prop: "answers", target: path.clone() }
            }
        }
    }
}
