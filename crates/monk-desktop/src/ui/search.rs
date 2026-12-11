//! A project's Search pane (Ctrl+Shift+F): search across files, with case,
//! whole-word and regex options, results as they are found, and replace
//! across files after a review of every change.

use dioxus::prelude::*;
use monk_app::grep::LineHit;
use monk_vault::diff::DiffLine;

use crate::actions::search as act;
use crate::session::Session;
use crate::state::{Grep, Ui};

#[component]
pub fn ProjectSearch() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let g = ui.grep.read().clone();
    let toggle = |s: Session, flip: fn(&mut Grep)| move |_| act::set_query(&s, ui, flip);
    let (s1, s2, s3, s4, s5) = (s.clone(), s.clone(), s.clone(), s.clone(), s.clone());
    let total: usize = g.files.iter().map(|f| f.lines.len()).sum();
    rsx! {
        div { class: "grep", role: "search",
            div { class: "grep-row",
                input {
                    class: "search grep-input",
                    r#type: "search",
                    placeholder: "Search files",
                    "aria-label": "Search across files",
                    initial_value: "{g.query.text}",
                    onmounted: move |e| async move { _ = e.set_focus(true).await; },
                    oninput: move |e| {
                        let text = e.value();
                        act::set_query(&s1, ui, move |g| g.query.text = text);
                    },
                    onkeydown: move |e| {
                        if e.key() == Key::Enter {
                            act::run(&s2, ui);
                        }
                    },
                }
            }
            div { class: "grep-row",
                button {
                    class: if g.query.case { "chip on" } else { "chip" },
                    title: "Match case",
                    "aria-pressed": "{g.query.case}",
                    onclick: toggle(s3.clone(), |g| g.query.case = !g.query.case),
                    "Aa"
                }
                button {
                    class: if g.query.whole_word { "chip on" } else { "chip" },
                    title: "Whole word",
                    "aria-pressed": "{g.query.whole_word}",
                    onclick: toggle(s3.clone(), |g| g.query.whole_word = !g.query.whole_word),
                    "W"
                }
                button {
                    class: if g.query.regex { "chip on" } else { "chip" },
                    title: "Regular expression",
                    "aria-pressed": "{g.query.regex}",
                    onclick: toggle(s3, |g| g.query.regex = !g.query.regex),
                    ".*"
                }
                if g.running {
                    span { class: "muted grep-status", "Searching…" }
                }
            }
            div { class: "grep-row",
                input {
                    class: "search grep-input",
                    r#type: "text",
                    placeholder: if g.query.regex { "Replace ($1 for a group)" } else { "Replace" },
                    "aria-label": "Replace with",
                    initial_value: "{g.replacement}",
                    oninput: move |e| {
                        let mut grep = ui.grep;
                        grep.write().replacement = e.value();
                    },
                }
                button {
                    title: "Review the change to every file before anything is written",
                    disabled: g.files.is_empty() || g.running,
                    onclick: move |_| act::plan_replace(&s4, ui),
                    "Replace all…"
                }
            }
            if let Some(status) = &g.status {
                div { class: "muted grep-status", role: "status", "{status}" }
            }
        }
        if let Some(plan) = &g.review {
            Review { plan: plan.clone() }
        } else {
            if let Some(title) = &g.title {
                div { class: "grep-title",
                    span { "{title}" }
                    button {
                        class: "icon-button",
                        title: "Clear",
                        onclick: move |_| {
                            let mut grep = ui.grep;
                            let mut g = grep.write();
                            g.title = None;
                            g.files.clear();
                        },
                        "\u{00d7}"
                    }
                }
            }
            div { class: "grep-results", "aria-label": "{total} results",
                for f in g.files.iter() {
                    div { key: "{f.path}", class: "grep-file",
                        div { class: "grep-path", title: "{f.path}",
                            span { class: "grep-name", "{base(&f.path)}" }
                            span { class: "grep-dir", "{dir(&f.path)}" }
                            span { class: "grep-count", "{f.lines.len()}" }
                        }
                        for hit in f.lines.iter() {
                            {
                                let (s, path, line, column) = (s5.clone(), f.path.clone(), hit.line, hit.column);
                                let (s_key, path_key) = (s.clone(), path.clone());
                                rsx! {
                                    div {
                                        key: "{hit.line}",
                                        class: "grep-line",
                                        role: "link",
                                        tabindex: "0",
                                        onclick: move |_| act::open_hit(&s, ui, &path, line, column),
                                        onkeydown: move |e| {
                                            if e.key() == Key::Enter {
                                                e.prevent_default();
                                                act::open_hit(&s_key, ui, &path_key, line, column);
                                            }
                                        },
                                        span { class: "grep-n", "{hit.line}" }
                                        Marked { hit: hit.clone() }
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

/// A result line with its matches marked.
#[component]
fn Marked(hit: LineHit) -> Element {
    let mut parts = Vec::new();
    let mut at = 0;
    for &(a, b) in &hit.ranges {
        if a < at || b > hit.text.len() {
            continue;
        }
        parts.push((false, hit.text[at..a].to_owned()));
        parts.push((true, hit.text[a..b].to_owned()));
        at = b;
    }
    parts.push((false, hit.text[at..].to_owned()));
    rsx! {
        span { class: "grep-text",
            for (i, (marked, text)) in parts.into_iter().enumerate() {
                if marked {
                    mark { key: "{i}", "{text}" }
                } else {
                    span { key: "{i}", "{text}" }
                }
            }
        }
    }
}

/// The planned replace, file by file, with Replace and Cancel.
#[component]
fn Review(plan: Vec<monk_app::grep::FileChange>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let count: usize = plan.iter().map(|c| c.count).sum();
    let files = plan.len();
    rsx! {
        div { class: "grep-review", role: "region", "aria-label": "Replace across files: review",
            p { class: "muted",
                "{count} replacements in {files} files. Nothing is written until you press Replace; a file changed since is left alone."
            }
            div { class: "actions",
                button { onclick: move |_| act::cancel_replace(ui), "Cancel" }
                button { class: "primary", onclick: move |_| act::apply_replace(&s, ui), "Replace in {files} files" }
            }
            Diffs { plan: plan.clone() }
        }
    }
}

/// Each file's change, as numbered lines added and removed.
#[component]
pub(crate) fn Diffs(plan: Vec<monk_app::grep::FileChange>) -> Element {
    rsx! {
        for c in plan.iter() {
            div { key: "{c.path}", class: "grep-file",
                div { class: "grep-path",
                    span { class: "grep-name", "{c.path}" }
                    span { class: "grep-count", "{c.count}" }
                }
                div { class: "diff",
                    for (h, hunk) in c.hunks.iter().enumerate() {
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

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}
