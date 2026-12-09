//! A PDF in the main pane, with its highlights beside it. The webview
//! draws the PDF (served by the asset handler, `actions::asset_url`); a
//! highlight is typed in (page, passage, note) and kept in the sidecar
//! note `monk_app::pdf` manages. A highlight's page button shows that
//! page.

use dioxus::prelude::*;
use monk_app::pdf::{Highlight, sidecar_path};
use monk_editor::path::base_name;

use crate::actions;
use crate::session::Session;
use crate::state::Ui;

#[component]
pub fn PdfView(path: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let _ = ui.rev.read();
    let mut page = use_signal(|| 1u32);
    let mut typed_page = use_signal(|| 1u32);
    let mut quote = use_signal(String::new);
    let mut note = use_signal(String::new);
    // Bumped after an add: the uncontrolled fields start over, empty.
    let mut form = use_signal(|| 0u64);

    let highlights = s.app.highlights(&path);
    let sidecar = sidecar_path(&path);
    let url = actions::asset_url(&s, &path);
    let shown = page();
    let (s_add, s_open, p_add) = (s.clone(), s.clone(), path.clone());
    let add = move |_| {
        let h = Highlight {
            page: *typed_page.peek(),
            quote: quote.peek().clone(),
            note: note.peek().clone(),
        };
        match s_add.app.add_highlight(&p_add, &h) {
            Ok(_) => {
                quote.set(String::new());
                note.set(String::new());
                form.with_mut(|f| *f += 1);
                let mut rev = ui.rev;
                rev.with_mut(|r| *r += 1);
                actions::refresh_lists(&s_add, ui);
            }
            Err(e) => ui.error(e.to_string()),
        }
    };
    let round = form();

    rsx! {
        div { class: "pdf-view",
            div { class: "pdf-page",
                match url {
                    Some(url) => rsx! {
                        object {
                            key: "{shown}",
                            class: "pdf-object",
                            data: "{url}#page={shown}",
                            r#type: "application/pdf",
                            div { class: "empty", "This window cannot show PDFs. Open {path} in another app." }
                        }
                    },
                    None => rsx! { div { class: "empty", "{path} cannot be served." } },
                }
            }
            aside { class: "pdf-side",
                h2 { class: "pdf-title", "{base_name(&path)}" }
                div { class: "pdf-go",
                    label { class: "muted", "Page " }
                    // Keyed by the page: a page button redraws the field
                    // (an uncontrolled field keeps what was typed otherwise).
                    for k in [shown] {
                    input {
                        key: "{k}",
                        r#type: "number",
                        min: "1",
                        "aria-label": "Page",
                        initial_value: "{shown}",
                        onchange: move |e| {
                            if let Ok(n) = e.value().parse::<u32>() && n > 0 {
                                page.set(n);
                                typed_page.set(n);
                            }
                        },
                    }
                    }
                }
                h3 { "Highlights" }
                if highlights.is_empty() {
                    p { class: "muted", "None yet. Type one in below." }
                }
                for (i, h) in highlights.iter().enumerate() {
                    div { key: "{i}", class: "highlight",
                        button {
                            class: "link-button",
                            title: "Show page {h.page}",
                            onclick: {
                                let p = h.page;
                                move |_| {
                                    page.set(p);
                                    typed_page.set(p);
                                }
                            },
                            "Page {h.page}"
                        }
                        if !h.quote.is_empty() {
                            blockquote { "{h.quote}" }
                        }
                        if !h.note.is_empty() {
                            p { class: "highlight-note", "{h.note}" }
                        }
                    }
                }
                // A key counts only on a root, which a loop body is.
                for r in [round] {
                    div { key: "{r}", class: "highlight-form",
                        h3 { "Add a highlight" }
                        label { class: "muted",
                            "Page "
                            // Redrawn whenever the shown page changes, so it
                            // never shows one page while another is saved.
                            for k in [shown] {
                                input {
                                    key: "{k}",
                                    r#type: "number",
                                    min: "1",
                                    "aria-label": "Highlight page",
                                    initial_value: "{k}",
                                    oninput: move |e| typed_page.set(e.value().parse().unwrap_or(0)),
                                }
                            }
                        }
                        textarea {
                            placeholder: "The passage (copy it from the page)",
                            "aria-label": "Passage",
                            initial_value: "",
                            oninput: move |e| quote.set(e.value()),
                        }
                        textarea {
                            placeholder: "Your note on it",
                            "aria-label": "Note",
                            initial_value: "",
                            oninput: move |e| note.set(e.value()),
                        }
                        button { onclick: add.clone(), "Add highlight" }
                    }
                }
                if !highlights.is_empty() {
                    button {
                        class: "link-button",
                        onclick: move |_| actions::open_in_tab(&s_open, ui, &sidecar),
                        "Open the highlights note"
                    }
                }
            }
        }
    }
}
