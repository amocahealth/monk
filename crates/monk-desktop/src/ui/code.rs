//! The code view: a file drawn from the editor engine's chunks, with a
//! line-number gutter, every cursor and selection, and only the lines
//! near the scroll position (the rest is empty room of the same height).
//! Typing goes into one hidden textarea that follows the caret, so input
//! methods work and the webview's own copy, cut and paste do too. All
//! text is inserted as text nodes.

use dioxus::prelude::*;
use monk_editor::code::LINE_PX;
use monk_editor::complete::{DocBlock, doc_blocks};
use monk_editor::engine::display::{Chunk, SegKind};
use monk_editor::find::Query;

use crate::actions::code as act;
use crate::actions::lsp;
use crate::session::Session;
use crate::state::{CodeBar, CodeHover, CodeList, ListKind, Modal, Panel, Ui};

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
    let servers = ui.lsp.read().clone();
    let list = ui.code_list.read().clone();
    let hover = ui.code_hover.read().clone();
    let (s_key, s_in, s_end, s_rep) = (s.clone(), s.clone(), s.clone(), s.clone());
    let (s_yes, s_no) = (s.clone(), s.clone());
    let mut panel = ui.panel;
    let mut look = ui.appearance;
    rsx! {
        div { class: "code-wrap",
            if let Some(server) = &servers.trust {
                div { class: "trust-banner", role: "alert",
                    span {
                        "Language servers run code from this folder (build scripts, macros). Trust it to start {server}?"
                    }
                    button { class: "primary", onclick: move |_| lsp::trust(&s_yes, ui, true), "Trust folder" }
                    button { onclick: move |_| lsp::trust(&s_no, ui, false), "Not now" }
                }
            }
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
                    if let Some(list) = list {
                        ListView { list, line, col }
                    }
                    if let Some(hover) = hover {
                        HoverBox { hover }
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
                if let Some(status) = &servers.status {
                    span { class: "lsp-status", role: "status", "{status}" }
                }
                button {
                    class: "problems-count",
                    title: "Problems (F8 goes to the next)",
                    onclick: move |_| {
                        panel.set(Panel::Problems);
                        look.with_mut(|a| a.panel.open = true);
                    },
                    span { class: "count sq-error", "\u{2715} {servers.errors}" }
                    span { class: "count sq-warning", "\u{26a0} {servers.warnings}" }
                }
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
                    span {
                        class: match line.mark {
                            Some(m) => format!("gutter mark sq-{}", m.css()),
                            None => "gutter".to_owned(),
                        },
                        "{first + i + 1}"
                    }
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
                                        class: seg_class(seg.class.map(|c| c.css()), seg.selected, seg.mark.map(|m| m.css())),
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

fn seg_class(css: Option<&str>, selected: bool, mark: Option<&str>) -> String {
    let mut out = css.unwrap_or_default().to_owned();
    if selected {
        out.push_str(" sel");
    }
    if let Some(m) = mark {
        out.push_str(" squiggle sq-");
        out.push_str(m);
    }
    out.trim().to_owned()
}

/// The new name for the symbol under the caret (F2).
#[component]
fn RenameBar() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let name = ui
        .code_rename
        .read()
        .as_ref()
        .map(|(_, n)| n.clone())
        .unwrap_or_default();
    let mut typed = use_signal(|| name.clone());
    rsx! {
        div { class: "code-bar", role: "dialog", "aria-label": "Rename symbol",
            input {
                class: "code-bar-input",
                "aria-label": "New name",
                initial_value: "{name}",
                onmounted: move |e| async move {
                    _ = e.set_focus(true).await;
                },
                oninput: move |e| typed.set(e.value()),
                onkeydown: move |e| {
                    e.stop_propagation();
                    match e.key() {
                        Key::Enter => lsp::rename(&s, ui, &typed.peek()),
                        Key::Escape => act::close_bar(ui),
                        _ => {}
                    }
                },
            }
            span { class: "muted", "Enter to review the rename, Esc to cancel" }
        }
    }
}

/// The list under the caret: completions, or code actions.
#[component]
fn ListView(list: CodeList, line: usize, col: usize) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let top = (line + 1) as f64 * LINE_PX;
    let label = match list.kind {
        ListKind::Completion => "Completions",
        ListKind::Actions => "Code actions",
    };
    rsx! {
        div {
            class: "code-list",
            style: "top: {top}px; left: calc(var(--gutter) + {col + 1}ch)",
            role: "listbox",
            "aria-label": "{label}",
            div { class: "code-list-items",
                for (i, (kind, text, detail, deprecated)) in list.rows.into_iter().enumerate() {
                    {
                        let s = s.clone();
                        rsx! {
                            div {
                                key: "{i}",
                                class: if i == list.selected { "code-item selected" } else { "code-item" },
                                role: "option",
                                "aria-selected": "{i == list.selected}",
                                // Keep the keyboard in the text.
                                onmousedown: move |e| {
                                    e.prevent_default();
                                    lsp::pick(&s, ui, i);
                                },
                                if let Some(k) = kind {
                                    span { class: "code-kind {k}", "{k}" }
                                }
                                span { class: if deprecated { "code-label deprecated" } else { "code-label" }, "{text}" }
                                if let Some(d) = detail {
                                    span { class: "code-detail", "{d}" }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(doc) = list.doc {
                div { class: "code-doc", Doc { markdown: doc } }
            }
        }
    }
}

/// What is shown about a place: its problems, then the server's words.
#[component]
fn HoverBox(hover: CodeHover) -> Element {
    let top = (hover.line + 1) as f64 * LINE_PX;
    rsx! {
        div {
            class: "code-hover",
            role: "tooltip",
            style: "top: {top}px; left: calc(var(--gutter) + {hover.col + 1}ch)",
            for (i, (sev, message, source)) in hover.problems.iter().enumerate() {
                div { key: "p{i}", class: "hover-problem sq-{sev}",
                    span { "{message}" }
                    if let Some(src) = source {
                        span { class: "muted", " ({src})" }
                    }
                }
            }
            if let Some(md) = &hover.markdown {
                Doc { markdown: md.clone() }
            }
        }
    }
}

/// A language server's Markdown, as text: code apart, prose as it is.
#[component]
fn Doc(markdown: String) -> Element {
    rsx! {
        for (i, b) in doc_blocks(&markdown).into_iter().enumerate() {
            match b {
                DocBlock::Code(code) => rsx! { pre { key: "{i}", class: "doc-code", "{code}" } },
                DocBlock::Text(text) => rsx! { p { key: "{i}", class: "doc-text", "{text}" } },
                DocBlock::Rule => rsx! { hr { key: "{i}" } },
            }
        }
    }
}

/// Every file's problems (the Problems pane).
#[component]
pub(crate) fn Problems() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let all = ui.problems.read().clone();
    if all.is_empty() {
        let note = if s.lsp.is_trusted() {
            "No problems reported. Language servers report them for the code files you open."
        } else {
            "No problems reported. Language servers start once you trust this folder."
        };
        return rsx! { p { class: "muted", "{note}" } };
    }
    rsx! {
        div { class: "problems", role: "list",
            for (path, list) in all {
                div { key: "{path}", class: "grep-file",
                    div { class: "grep-path", title: "{path}",
                        span { class: "grep-name", "{path}" }
                        span { class: "grep-count", "{list.len()}" }
                    }
                    for p in list {
                        {
                            let (s, path, from, to) = (s.clone(), path.clone(), p.from, p.to);
                            let (s2, path2) = (s.clone(), path.clone());
                            rsx! {
                                div {
                                    key: "{p.from}-{p.message}",
                                    class: "grep-line problem",
                                    role: "link",
                                    tabindex: "0",
                                    onclick: move |_| lsp::open_problem(&s, ui, &path, from, to),
                                    onkeydown: move |e| {
                                        if e.key() == Key::Enter {
                                            e.prevent_default();
                                            lsp::open_problem(&s2, ui, &path2, from, to);
                                        }
                                    },
                                    span { class: "sev sq-{p.severity.name()}", "{p.severity.name()}" }
                                    span { class: "grep-text", "{p.message}" }
                                    span { class: "grep-n", "{p.line}:{p.column}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Edits a language server made across files (a rename, a code action):
/// every change shown before anything is written.
#[component]
pub(crate) fn ReviewDialog() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let Some(r) = ui.review.read().clone() else {
        return rsx! {};
    };
    let count: usize = r.plan.iter().map(|c| c.count).sum();
    let files = r.plan.len();
    let mut modal = ui.modal;
    rsx! {
        div { class: "review", role: "dialog", "aria-label": "{r.title}",
            h2 { "{r.title}" }
            p { class: "muted",
                "{count} edits in {files} files. Nothing is written until you press Apply; a file changed since is left alone."
            }
            div { class: "actions",
                button { onclick: move |_| { lsp::cancel_review(ui); modal.set(Modal::None); }, "Cancel" }
                button {
                    class: "primary",
                    onmounted: move |e| async move { _ = e.set_focus(true).await; },
                    onclick: move |_| lsp::apply_review(&s, ui),
                    "Apply to {files} files"
                }
            }
            crate::ui::search::Diffs { plan: r.plan.clone() }
        }
    }
}

/// Find and replace, or go to line, over the code.
#[component]
fn CodeBarView(bar: CodeBar) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    if bar == CodeBar::Rename {
        return rsx! { RenameBar {} };
    }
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
