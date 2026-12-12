//! Actions of the research views: writes shown for review before they
//! happen, and work that goes online (a lookup, Zotero) run off the
//! window's thread so the window keeps answering.

use dioxus::prelude::*;
use monk_app::App;
use monk_app::research::{ImportFrom, Plan};

use crate::actions;
use crate::session::Session;
use crate::state::{Modal, ResearchTab, Ui};

/// Show `plan` for review; nothing is written until it is approved.
pub(crate) fn review(mut ui: Ui, plan: Plan) {
    if plan.is_empty() {
        let text = if plan.summary.is_empty() {
            "Nothing would change.".to_owned()
        } else {
            format!("Nothing would change: {}.", plan.summary)
        };
        return ui.toast(text, false);
    }
    ui.plan.set(Some(plan));
    ui.modal.set(Modal::Plan);
}

/// Write the plan under review.
pub(crate) fn apply(s: &Session, mut ui: Ui) {
    let Some(plan) = ui.plan.write().take() else {
        return;
    };
    ui.modal.set(Modal::None);
    if !actions::settle(s, ui) {
        return;
    }
    match s.app.apply_plan(&plan) {
        Ok(done) => {
            let n = done.written.len();
            ui.toast(
                format!("Wrote {n} {}", if n == 1 { "file" } else { "files" }),
                false,
            );
            for (path, why) in &done.skipped {
                ui.error(format!("{path} was not written: {why}"));
            }
        }
        Err(e) => ui.error(e.to_string()),
    }
    actions::refresh_lists(s, ui);
    let mut rev = ui.rev;
    rev += 1;
    if ui.view.peek().path().is_some() {
        actions::reload(s, ui);
    }
}

/// Drop the plan under review.
pub(crate) fn cancel(mut ui: Ui) {
    ui.plan.set(None);
    ui.modal.set(Modal::None);
}

/// Run `job` on a thread of its own (it may go online), saying `what` is
/// running meanwhile; then show the plan it made for review.
pub(crate) fn plan_in_background(
    s: &Session,
    mut ui: Ui,
    what: &str,
    job: impl FnOnce(&App) -> Result<Plan, String> + Send + 'static,
) {
    if ui.research.peek().busy.is_some() {
        return ui.toast("Wait for the running lookup to finish.", false);
    }
    ui.research.write().busy = Some(what.to_owned());
    let app = s.app.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        _ = tx.send(job(&app));
    });
    ui.spawn(async move {
        let out = rx
            .await
            .unwrap_or_else(|_| Err("the lookup stopped".to_owned()));
        ui.research.write().busy = None;
        match out {
            Ok(plan) => review(ui, plan),
            Err(e) => ui.error(e),
        }
    });
}

/// Plan an import from `from` (a file, pasted text, or Zotero, which is
/// asked on this machine only).
pub(crate) fn import(s: &Session, ui: Ui, from: ImportFrom) {
    let what = match &from {
        ImportFrom::Zotero { .. } => "Asking Zotero...",
        _ => "Reading the bibliography...",
    };
    plan_in_background(s, ui, what, move |app| {
        let fetch = app.fetcher().map_err(|e| e.to_string())?;
        app.plan_import(&from, &fetch).map_err(|e| e.to_string())
    });
}

/// Look up a work by identifier and plan its note. Goes online.
pub(crate) fn lookup(s: &Session, ui: Ui, raw: String) {
    plan_in_background(s, ui, "Looking it up...", move |app| {
        let fetch = app.fetcher().map_err(|e| e.to_string())?;
        app.plan_lookup(&raw, &fetch).map_err(|e| e.to_string())
    });
}

/// Fill a source's empty properties from its identifier. Goes online.
pub(crate) fn fill_metadata(s: &Session, ui: Ui, path: String) {
    plan_in_background(s, ui, "Looking up its metadata...", move |app| {
        let fetch = app.fetcher().map_err(|e| e.to_string())?;
        app.plan_fill_metadata(&path, &fetch)
            .map_err(|e| e.to_string())
    });
}

/// Link a source to the vault's sources it cites, from OpenAlex. Goes
/// online.
pub(crate) fn fetch_references(s: &Session, ui: Ui, path: String) {
    plan_in_background(s, ui, "Asking OpenAlex what it cites...", move |app| {
        let fetch = app.fetcher().map_err(|e| e.to_string())?;
        app.plan_fetch_references(&path, &fetch)
            .map_err(|e| e.to_string())
    });
}

/// Export the picked sources (all of them when none is picked) to `to`.
pub(crate) fn export(s: &Session, ui: Ui, to: &str) {
    let picked: Vec<String> = ui.research.peek().picked.iter().cloned().collect();
    match s.app.plan_bib_export(&picked, to) {
        Ok(plan) => review(ui, plan),
        Err(e) => ui.error(e.to_string()),
    }
}

/// Add the research types to the vault, after review.
pub(crate) fn add_types(s: &Session, ui: Ui) {
    match s.app.plan_type_pack("research") {
        Ok(plan) => review(ui, plan),
        Err(e) => ui.error(e.to_string()),
    }
}

/// Set `status` on every picked source.
pub(crate) fn set_status(s: &Session, ui: Ui, status: &str) {
    let picked: Vec<String> = ui.research.peek().picked.iter().cloned().collect();
    let value = serde_json::Value::String(status.to_owned());
    let mut done = 0;
    for path in &picked {
        match s.app.set_property(path, "status", &value) {
            Ok(_) => done += 1,
            Err(e) => ui.error(format!("{path}: {e}")),
        }
    }
    if done > 0 {
        ui.toast(format!("Marked {done} as {status}"), false);
        let mut rev = ui.rev;
        rev += 1;
    }
}

/// Open a research view in a tab of its own.
pub(crate) fn open_tab(s: &Session, ui: Ui, tab: ResearchTab) {
    actions::open_in_tab(s, ui, tab.tab());
}

// ------------------------------------------------------ claims and evidence

/// Plan a new `type_name` note called `title`, linked to `target` through
/// `prop` ("+ Evidence for": `Evidence`, `supports`), for review.
pub(crate) fn new_linked(
    s: &Session,
    ui: Ui,
    type_name: &str,
    title: &str,
    prop: &str,
    target: &str,
) {
    let title = title.trim();
    if title.is_empty() {
        return ui.error("Give the new note a title");
    }
    match s
        .app
        .plan_research_note(type_name, title, &[(prop, target)])
    {
        Ok(plan) => review(ui, plan),
        Err(e) => ui.error(e.to_string()),
    }
}

/// Dismiss contradiction `key`, or bring it back.
pub(crate) fn dismiss_contradiction(s: &Session, ui: Ui, key: &str, on: bool) {
    match s.app.dismiss_contradiction(key, on) {
        Ok(()) => {
            let mut rev = ui.rev;
            rev += 1;
        }
        Err(e) => ui.error(e.to_string()),
    }
}

/// Set a hypothesis's `status` (the board's drop).
pub(crate) fn set_hypothesis_status(s: &Session, ui: Ui, path: &str, status: &str) {
    let value = serde_json::Value::String(status.to_owned());
    match s.app.set_property(path, "status", &value) {
        Ok(_) => {
            crate::actions::refresh_lists(s, ui);
            let mut rev = ui.rev;
            rev += 1;
        }
        Err(e) => ui.error(format!("{path}: {e}")),
    }
}

/// Put `text` in the agent's question box and show the agent: the user
/// reads it, edits it and sends it. The agent's writes still wait for
/// approval.
pub(crate) fn ask_agent(ui: Ui, text: String) {
    let mut d = ui.agent_draft;
    d.with_mut(|(n, t)| {
        *n += 1;
        *t = text;
    });
    let mut p = ui.panel;
    p.set(crate::state::Panel::Agent);
    if !ui.appearance.peek().panel.open {
        crate::actions::look::toggle_side(ui, monk_app::appearance::Which::Panel);
    }
}

// ---------------------------------------------------------------- bridges

/// What a bridges computation gives the view.
pub(crate) type Computed = Option<Result<monk_app::bridges::BridgeView, String>>;

/// Compare the vault's concepts and claims off the window's thread, then
/// put the answer in `out`.
pub(crate) fn compute_bridges(s: &Session, ui: Ui, mut out: Signal<Computed>) {
    let st = ui.research.peek().clone();
    let min = st.min_similarity as f32 / 100.0;
    let app = s.app.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        _ = tx.send(app.bridges(min, st.show_settled).map_err(|e| e.to_string()));
    });
    out.set(None);
    ui.spawn(async move {
        let got = rx
            .await
            .unwrap_or_else(|_| Err("the comparison stopped".to_owned()));
        out.set(Some(got));
    });
}

/// Plan accepting a bridge, for review.
pub(crate) fn accept_bridge(s: &Session, ui: Ui, a: &str, b: &str, how: monk_app::bridges::Accept) {
    match s.app.plan_bridge(a, b, how) {
        Ok(plan) => review(ui, plan),
        Err(e) => ui.error(e.to_string()),
    }
}

/// Dismiss bridge `key` (or bring it back), and drop it from `view`.
pub(crate) fn dismiss_bridge(s: &Session, ui: Ui, key: &str, on: bool, mut view: Signal<Computed>) {
    if let Err(e) = s.app.dismiss_bridge(key, on) {
        return ui.error(e.to_string());
    }
    if on && let Some(Ok(v)) = view.write().as_mut() {
        v.suggestions.retain(|b| b.key != key);
        v.matches.retain(|b| b.key != key);
    }
}

/// Look the concept at `path` up in Wikidata and MeSH, off the window's
/// thread (network; only its title is sent).
pub(crate) fn lookup_concept(
    s: &Session,
    mut ui: Ui,
    path: &str,
    mut out: Signal<Option<Result<Vec<monk_app::research::model::ontology::Candidate>, String>>>,
) {
    if ui.research.peek().busy.is_some() {
        return ui.toast("Wait for the running lookup to finish.", false);
    }
    ui.research.write().busy = Some("Asking Wikidata and MeSH".to_owned());
    let app = s.app.clone();
    let path = path.to_owned();
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let got = app
            .fetcher()
            .and_then(|f| app.lookup_concept(&path, &f))
            .map_err(|e| e.to_string());
        _ = tx.send(got);
    });
    ui.spawn(async move {
        let got = rx
            .await
            .unwrap_or_else(|_| Err("the lookup stopped".to_owned()));
        ui.research.write().busy = None;
        out.set(Some(got));
    });
}

/// Plan setting a concept's ids from `pick`, for review.
pub(crate) fn pick_concept_id(
    s: &Session,
    ui: Ui,
    path: &str,
    pick: &monk_app::research::model::ontology::Candidate,
) {
    match s.app.plan_concept_ids(path, pick) {
        Ok(plan) => review(ui, plan),
        Err(e) => ui.error(e.to_string()),
    }
}
