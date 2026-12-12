//! Reports (docs/reports.md): the New report dialog, which sends a
//! request to the agent panel, and the banner on a report note. The
//! request, the preview and the check are `monk_app::report`.

use dioxus::prelude::*;
use monk_app::report::{Kind, Scope};

use crate::actions;
use crate::session::Session;
use crate::state::Ui;
use crate::ui::markdown::{self, Cx};
use crate::ui::views::{ChartFigure, Drawn};

/// Pick a kind and the notes; see what Monk will send; ask the agent.
#[component]
pub(crate) fn NewReport() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    // The open note's folder is the first guess.
    let folder = ui
        .note()
        .and_then(|n| n.path.rsplit_once('/').map(|(f, _)| f.to_owned()))
        .unwrap_or_default();
    let mut kind = use_signal(|| Kind::Briefing);
    let mut form = use_signal(|| "folder".to_owned());
    let mut text = use_signal(|| folder.clone());
    let mut title = use_signal(String::new);
    let busy = ui.chat.read().busy;
    let scope = Scope::from_form(&form(), &text());
    let request = scope
        .as_ref()
        .map(|sc| s.app.report_request(kind(), &title(), sc));
    let hint = Scope::FORMS
        .iter()
        .find(|(f, _)| *f == form())
        .map_or("", |(_, h)| *h);
    let send = request.as_ref().and_then(|r| r.as_ref().ok()).cloned();
    let shown = format!(
        "New {}: {}",
        kind().label().to_lowercase(),
        scope.as_ref().map(Scope::describe).unwrap_or_default()
    );
    rsx! {
        div { class: "modal-title", "New report" }
        p { class: "muted", "The agent reads the notes and writes the report; you approve it before it is saved in Reports/." }
        div { class: "report-form",
            label { "Kind"
                select {
                    "aria-label": "Report kind",
                    onchange: move |e| {
                        if let Some(k) = Kind::parse(&e.value()) {
                            kind.set(k);
                        }
                    },
                    for k in Kind::ALL {
                        option { value: "{k.as_str()}", selected: k == kind(), "{k.label()}" }
                    }
                }
            }
            label { "From"
                select {
                    "aria-label": "Which notes",
                    onchange: move |e| form.set(e.value()),
                    for (f, _) in Scope::FORMS {
                        option { value: "{f}", selected: f == form(), "{f}" }
                    }
                }
            }
            input {
                r#type: "text",
                class: "modal-input",
                placeholder: "{hint}",
                "aria-label": "{hint}",
                initial_value: "{folder}",
                oninput: move |e| text.set(e.value()),
            }
            input {
                r#type: "text",
                class: "modal-input",
                placeholder: "Title (optional)",
                "aria-label": "Report title",
                initial_value: "",
                oninput: move |e| title.set(e.value()),
            }
        }
        match &request {
            None => rsx! { p { class: "muted", "{hint}" } },
            Some(Err(e)) => rsx! { p { class: "error-box", "{e}" } },
            Some(Ok(r)) => rsx! {
                div { class: "report-preview",
                    p {
                        if r.total > r.sources.len() {
                            "The first {r.sources.len()} of {r.total} notes; the report goes to {r.path}."
                        } else {
                            "{r.sources.len()} notes; the report goes to {r.path}."
                        }
                    }
                    details {
                        summary { "What Monk counts in them" }
                        pre { class: "report-digest", "{r.digest}" }
                    }
                }
            },
        }
        div { class: "actions",
            button {
                disabled: send.is_none() || busy,
                title: if busy { "The agent is busy" } else { "Send the request to the agent panel" },
                onclick: move |_| {
                    if let Some(r) = &send {
                        actions::report_ask(&s, ui, &shown, &r.question);
                    }
                },
                "Write report"
            }
            button {
                onclick: move |_| {
                    let mut m = ui.modal;
                    m.set(crate::state::Modal::None);
                },
                "Cancel"
            }
        }
    }
}

/// On a report: its kind, what changed since it was written, and
/// Regenerate, which asks the agent for an edit to review.
#[component]
pub(crate) fn ReportBanner(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let Some(status) = s.app.report_status(&path) else {
        return rsx! {};
    };
    let kind = status
        .kind
        .as_deref()
        .and_then(Kind::parse)
        .map_or("Report", Kind::label);
    let summary = status.summary();
    let busy = ui.chat.read().busy;
    let (s_html, s_pdf) = (s.clone(), s.clone());
    let (p_html, p_pdf, p_ig) = (path.clone(), path.clone(), path.clone());
    let shown = ui.infographic.read().as_deref() == Some(path.as_str());
    let mut infographic = ui.infographic;
    let regen = move |_| match s.app.report_regenerate(&path) {
        Ok(q) => actions::report_ask(&s, ui, "Regenerate this report", &q),
        Err(e) => ui.error(e.to_string()),
    };
    rsx! {
        div { class: if summary.is_some() { "report-banner stale" } else { "report-banner" }, role: "note",
            span { class: "report-kind", "{kind}" }
            match &summary {
                Some(text) => rsx! { span { "{text}" } },
                None => rsx! { span { class: "muted", "Sources unchanged since it was written" } },
            }
            button {
                class: "link-button",
                disabled: busy,
                title: "Ask the agent to update this report; you review the edit",
                onclick: regen,
                "Regenerate"
            }
            div { class: "segmented", role: "group", aria_label: "Show the report as",
                button {
                    class: if shown { "" } else { "on" },
                    aria_pressed: "{!shown}",
                    onclick: move |_| infographic.set(None),
                    "Document"
                }
                button {
                    class: if shown { "on" } else { "" },
                    aria_pressed: "{shown}",
                    title: "Its summary, numbers, charts, findings and sources on one page",
                    onclick: move |_| infographic.set(Some(p_ig.clone())),
                    "Infographic"
                }
            }
            button {
                class: "link-button",
                title: "Write the infographic as a self-contained page and open it",
                onclick: move |_| actions::infographic(&s_html, ui, &p_html, false),
                "Export HTML"
            }
            button {
                class: "link-button",
                title: "Print the infographic to PDF (needs a Chromium-family browser)",
                onclick: move |_| actions::infographic(&s_pdf, ui, &p_pdf, true),
                "PDF"
            }
        }
    }
}

/// A report as an infographic (docs/reports.md): what
/// `monk_app::App::infographic` worked out, which is what the exported page
/// shows. Charts follow the app's light or dark look; a citation in the
/// summary or a finding, and a source, open their note.
#[component]
pub(crate) fn InfographicView(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let ig = match s.app.infographic(&path) {
        Ok(ig) => ig,
        Err(e) => return rsx! { p { class: "muted", "No infographic: {e}" } },
    };
    let cx = Cx::new(s.clone(), ui);
    let dark = monk_app::charts::dark_of(ui.appearance.read().mode);
    let meta = ig.meta.join(" \u{b7} ");
    let charts: Vec<Drawn> = ig
        .charts
        .iter()
        .map(|d| Drawn(std::rc::Rc::new(monk_app::charts::draw(d, dark))))
        .collect();
    rsx! {
        article { class: "ig", aria_label: "Infographic",
            header { class: "ig-head",
                if let Some(k) = &ig.kind {
                    div { class: "ig-kind", "{k}" }
                }
                h2 { class: "ig-title", "{ig.title}" }
                div { class: "ig-meta", "{meta}" }
            }
            if !ig.summary.is_empty() {
                section { class: "ig-summary", {markdown::nodes(&ig.summary, &cx)} }
            }
            section { class: "ig-tiles",
                for (i, t) in ig.tiles.iter().enumerate() {
                    div { key: "{i}", class: "ig-tile",
                        span { class: "n", "{t.value}" }
                        span { class: "l", "{t.label}" }
                    }
                }
            }
            if !charts.is_empty() {
                section { class: "ig-charts",
                    for (i, out) in charts.into_iter().enumerate() {
                        ChartFigure { key: "{i}", out }
                    }
                }
            }
            if !ig.findings.is_empty() {
                section { class: "ig-section",
                    h3 { "Key findings" }
                    ul { class: "ig-findings",
                        for (i, f) in ig.findings.iter().enumerate() {
                            li { key: "{i}", {markdown::nodes(f, &cx)} }
                        }
                    }
                }
            }
            if !ig.sources.is_empty() {
                section { class: "ig-section",
                    h3 { "Sources" }
                    ol { class: "ig-sources",
                        for src in ig.sources.iter() {
                            {
                                let s = s.clone();
                                let p = src.path.clone();
                                rsx! {
                                    li { key: "{src.path}",
                                        button {
                                            class: "link-button",
                                            title: "Open {src.path}",
                                            onclick: move |_| actions::open(&s, ui, &p),
                                            "{src.title}"
                                        }
                                        for d in src.detail.iter() {
                                            span { class: "k", " {d}" }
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
