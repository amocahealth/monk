//! The code view: a file drawn from the editor engine's chunks, with a
//! line-number gutter, every cursor and selection, and only the lines
//! near the scroll position (the rest is empty room of the same height).
//! Typing goes into one hidden textarea that follows the caret, so input
//! methods work and the webview's own copy, cut and paste do too. All
//! text is inserted as text nodes.

use dioxus::prelude::*;
use monk_editor::code::LINE_PX;
use monk_editor::engine::display::{Chunk, SegKind};
use monk_editor::find::Query;

use crate::actions::code as act;
use crate::session::Session;
use crate::state::{CodeBar, Ui};

/// The open code file.
#[component]
pub(crate) fn CodeView(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let chunks = ui.code_chunks.read().clone();
    let (line, col, cursors) = *ui.code_caret.read();
    let total: usize = chunks.iter().map(|c| c.len).sum::<usize>().max(1);
    let digits = total.to_string().len().max(2) + 2;
    let lang = monk_editor::lang::for_path(&path).name;
    let height = total as f64 * LINE_PX;
    let caret_top = line as f64 * LINE_PX;
    let bar = *ui.code_bar.read();
    let (s_key, s_in, s_end, s_rep) = (s.clone(), s.clone(), s.clone(), s.clone());
    rsx! {
        div { class: "code-wrap",
            if let Some(bar) = bar {
                CodeBarView { bar }
            }
            div {
                class: "code-view",
                style: "--gutter: {digits}ch",
                onmounted: move |_| act::mounted(ui),
                onscroll: move |e| act::scrolled(ui, e.scroll_top(), f64::from(e.client_height())),
                div { class: "code-lines", style: "height: {height}px",
                    for chunk in chunks {
                        CodeChunk { key: "{chunk.id}", chunk }
                    }
                    textarea {
                        class: "code-input",
                        style: "top: {caret_top}px; left: calc(var(--gutter) + {col + 1}ch)",
                        "aria-label": "Code editor: {path}",
                        spellcheck: "false",
                        autocomplete: "off",
                        "autocapitalize": "off",
                        "autocorrect": "off",
                        wrap: "off",
                        onkeydown: move |e| act::key(&s_key, ui, &e),
                        oninput: move |e| act::input(&s_in, ui, &e.value()),
                        oncompositionstart: move |_| act::composing(ui, None),
                        oncompositionupdate: move |e| act::composing(ui, Some(&e.data().data())),
                        oncompositionend: move |e| act::composed(&s_end, ui, &e.data().data()),
                    }
                }
            }
            input {
                class: "code-report",
                r#type: "text",
                hidden: true,
                "aria-hidden": "true",
                tabindex: "-1",
                oninput: move |e| act::report(&s_rep, ui, &e.value()),
            }
            div { class: "code-status muted",
                span { "{lang}" }
                span { "Ln {line + 1}, Col {col + 1}" }
                if cursors > 1 {
                    span { "{cursors} cursors" }
                }
            }
        }
    }
}

/// Lines drawn together; skipped by the diff while equal to last time's.
#[component]
fn CodeChunk(chunk: Chunk) -> Element {
    if chunk.is_placeholder() {
        let h = chunk.len as f64 * LINE_PX;
        return rsx! { div { class: "code-room", style: "height: {h}px" } };
    }
    let first = chunk.first;
    rsx! {
        div { class: "code-chunk",
            for (i, line) in chunk.lines.iter().enumerate() {
                div {
                    class: if line.segs.iter().any(|s| s.kind == SegKind::Caret { primary: true }) { "code-line current" } else { "code-line" },
                    key: "{i}",
                    "data-line": "{first + i}",
                    span { class: "gutter", "{first + i + 1}" }
                    span { class: "code-text",
                        for (k, seg) in line.segs.iter().enumerate() {
                            match seg.kind {
                                SegKind::Caret { primary } => rsx! {
                                    span { key: "{k}", class: if primary { "caret primary" } else { "caret" } }
                                },
                                SegKind::Preedit => rsx! {
                                    span { key: "{k}", class: "preedit", "{seg.text}" }
                                },
                                SegKind::Text => rsx! {
                                    span {
                                        key: "{k}",
                                        class: seg_class(seg.class.map(|c| c.css()), seg.selected),
                                        "data-at": "{seg.at}",
                                        "{seg.text}"
                                    }
                                },
                            }
                        }
                        if line.eol_selected {
                            span { class: "eol sel", " " }
                        }
                    }
                }
            }
        }
    }
}

fn seg_class(css: Option<&str>, selected: bool) -> String {
    match (css, selected) {
        (Some(c), true) => format!("{c} sel"),
        (Some(c), false) => c.to_owned(),
        (None, true) => "sel".to_owned(),
        (None, false) => String::new(),
    }
}

/// Find and replace, or go to line, over the code.
#[component]
fn CodeBarView(bar: CodeBar) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    if bar == CodeBar::GoTo {
        let (line, _, _) = *ui.code_caret.read();
        let s2 = s.clone();
        return rsx! {
            div { class: "code-bar", role: "dialog", "aria-label": "Go to line",
                input {
                    class: "code-bar-input",
                    placeholder: "Line, or line:column (now {line + 1})",
                    onmounted: move |e| async move { _ = e.set_focus(true).await; },
                    onkeydown: move |e| {
                        e.stop_propagation();
                        match e.key() {
                            Key::Enter => {}
                            Key::Escape => act::close_bar(ui),
                            _ => {}
                        }
                    },
                    onchange: move |e| act::go_to(&s2, ui, &e.value()),
                }
            }
        };
    }
    let find = ui
        .code
        .read()
        .as_ref()
        .and_then(|(_, c)| c.find.clone())
        .unwrap_or_default();
    let count = match (&find.error, find.matches.len(), find.current) {
        (Some(_), _, _) => "Bad pattern".to_owned(),
        (None, 0, _) if !find.query.text.is_empty() => "No results".to_owned(),
        (None, 0, _) => String::new(),
        (None, n, Some(i)) => format!("{} of {n}", i + 1),
        (None, n, None) => format!("{n} found"),
    };
    let q = find.query.clone();
    let toggle = |s: Session, ui: Ui, f: fn(&mut Query)| {
        move |_| {
            let mut q = act::query(ui);
            f(&mut q);
            act::find_query(&s, ui, q);
        }
    };
    let (s1, s2, s3, s4, s5, s6, s7) = (
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
    );
    rsx! {
        div { class: "code-bar", role: "search",
            div { class: "code-bar-row",
                input {
                    class: "code-bar-input",
                    placeholder: "Find",
                    "aria-label": "Find",
                    initial_value: "{q.text}",
                    onmounted: move |e| async move { _ = e.set_focus(true).await; },
                    oninput: move |e| {
                        let mut q = act::query(ui);
                        q.text = e.value();
                        act::find_query(&s1, ui, q);
                    },
                    onkeydown: move |e| {
                        e.stop_propagation();
                        match e.key() {
                            Key::Enter if e.modifiers().alt() => act::find_select_all(&s2, ui),
                            Key::Enter => act::find_step(&s2, ui, !e.modifiers().shift()),
                            Key::Escape => act::close_bar(ui),
                            _ => {}
                        }
                    },
                }
                button {
                    class: if q.case { "chip on" } else { "chip" },
                    title: "Match case",
                    onclick: toggle(s3.clone(), ui, |q| q.case = !q.case),
                    "Aa"
                }
                button {
                    class: if q.whole_word { "chip on" } else { "chip" },
                    title: "Whole word",
                    onclick: toggle(s3.clone(), ui, |q| q.whole_word = !q.whole_word),
                    "W"
                }
                button {
                    class: if q.regex { "chip on" } else { "chip" },
                    title: "Regular expression",
                    onclick: toggle(s3, ui, |q| q.regex = !q.regex),
                    ".*"
                }
                span { class: "code-bar-count muted", title: find.error.clone().unwrap_or_default(), "{count}" }
                button { class: "icon-button", title: "Previous (Shift+Enter)", onclick: move |_| act::find_step(&s4, ui, false), "\u{2191}" }
                button { class: "icon-button", title: "Next (Enter)", onclick: move |_| act::find_step(&s5, ui, true), "\u{2193}" }
                button { class: "icon-button", title: "A cursor on every match (Alt+Enter)", onclick: move |_| act::find_select_all(&s6, ui), "All" }
                button { class: "icon-button", title: "Close (Esc)", onclick: move |_| act::close_bar(ui), "\u{00d7}" }
            }
            if find.replacing {
                div { class: "code-bar-row",
                    input {
                        class: "code-bar-input",
                        placeholder: "Replace",
                        "aria-label": "Replace with",
                        initial_value: "{find.replace}",
                        oninput: move |e| act::find_replacement(ui, &e.value()),
                        onkeydown: move |e| {
                            e.stop_propagation();
                            if e.key() == Key::Escape {
                                act::close_bar(ui);
                            }
                        },
                    }
                    button { onclick: { let s = s7.clone(); move |_| act::replace(&s, ui, false) }, "Replace" }
                    button { onclick: move |_| act::replace(&s7, ui, true), "Replace all" }
                }
            }
        }
    }
}
