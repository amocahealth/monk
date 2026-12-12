//! The graph view: notes and links as an SVG, laid out in Rust
//! (`monk_view::layout`), so the page runs no script of its own. A
//! Cypher box picks the notes (a statement returning `id`, or the name of
//! a query in `[queries]`), optionally around one note. Wheel or buttons
//! zoom, dragging the background pans, a click opens a note
//! (Ctrl/Cmd+click: in a new tab).

use dioxus::prelude::*;
use monk_app::graph::{GraphQuery, Laid, NodeKind};

use crate::session::Session;
use crate::state::Ui;
use crate::ui::graphsvg::{Camera, GraphCanvas, ZoomButtons};

#[component]
pub fn GraphView() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut query = use_signal(String::new);
    let mut around = use_signal(String::new);
    let mut depth = use_signal(|| 2u32);
    let mut tags = use_signal(|| false);
    let mut result = use_signal(|| None::<Result<Laid, String>>);
    let mut camera = use_signal(|| Camera::HOME);

    // Which run is the latest: an older one that ends later is dropped.
    let mut round = use_signal(|| 0u64);
    let run = {
        let s = s.clone();
        move || {
            let center = around.peek().trim().to_owned();
            let q = GraphQuery {
                query: query.peek().clone(),
                center: (!center.is_empty()).then_some(center),
                depth: *depth.peek(),
                tags: *tags.peek(),
                ..GraphQuery::default()
            };
            let this = *round.peek() + 1;
            round.set(this);
            result.set(None);
            // The query (up to its time limit) and the layout run on a
            // thread of their own, so the window keeps answering.
            let app = s.app.clone();
            let (tx, rx) = tokio::sync::oneshot::channel();
            std::thread::spawn(move || {
                _ = tx.send(app.graph_view(&q).map_err(|e| e.to_string()));
            });
            spawn(async move {
                let out = rx
                    .await
                    .unwrap_or_else(|_| Err("the graph query stopped".to_owned()));
                if *round.peek() == this {
                    result.set(Some(out));
                    camera.set(Camera::HOME);
                }
            });
        }
    };
    // The whole vault, the first time.
    use_hook({
        let mut run = run.clone();
        move || run()
    });
    let (mut run_q, mut run_a, mut run_b, mut run_d, mut run_t) =
        (run.clone(), run.clone(), run.clone(), run.clone(), run);

    let saved = s.app.saved_queries();
    let notes = ui.notes.read().clone();
    let body = match result() {
        None => rsx! { div { class: "muted", "Loading the graph..." } },
        Some(Err(e)) => rsx! { div { class: "error-box", "{e}" } },
        Some(Ok(g)) => {
            let count = g.nodes.iter().filter(|n| n.kind == NodeKind::Note).count();
            let links = g.edges.len();
            let truncated = g.truncated;
            rsx! {
                div { class: "graph-count muted",
                    "{count} notes, {links} links"
                    if truncated { " (cut at the limit)" }
                }
                GraphCanvas { laid: g, camera }
            }
        }
    };

    rsx! {
        div { class: "graph-view",
            h1 { class: "note-title", "Graph" }
            div { class: "graph-controls",
                input {
                    class: "graph-query",
                    r#type: "text",
                    list: "graph-queries",
                    placeholder: "Cypher returning note ids as `id`, or a saved query; empty: every note",
                    "aria-label": "Graph query",
                    oninput: move |e| query.set(e.value()),
                    onkeydown: move |e| if e.key() == Key::Enter { run_q() },
                }
                datalist { id: "graph-queries",
                    for (name, text) in saved.iter() {
                        option { key: "{name}", value: "{name}", "{text}" }
                    }
                }
                input {
                    class: "graph-around",
                    r#type: "text",
                    list: "graph-notes",
                    placeholder: "Around a note (optional)",
                    "aria-label": "Center note",
                    oninput: move |e| around.set(e.value()),
                    onkeydown: move |e| if e.key() == Key::Enter { run_a() },
                }
                datalist { id: "graph-notes",
                    for n in notes.iter().take(500) {
                        option { key: "{n.path}", value: "{n.path}" }
                    }
                }
                label { class: "muted",
                    "Depth "
                    select {
                        "aria-label": "Depth",
                        onchange: move |e| {
                            depth.set(e.value().parse().unwrap_or(2));
                            run_d();
                        },
                        for d in 1..=4u32 {
                            option { key: "{d}", value: "{d}", selected: d == depth(), "{d}" }
                        }
                    }
                }
                label { class: "muted",
                    input {
                        r#type: "checkbox",
                        checked: tags(),
                        onchange: move |e| {
                            tags.set(e.checked());
                            run_t();
                        },
                    }
                    " Tags"
                }
                button { onclick: move |_| run_b(), "Show" }
                ZoomButtons { camera }
            }
            {body}
        }
    }
}
