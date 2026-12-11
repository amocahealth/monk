//! The graph view: notes and links as an SVG, laid out in Rust
//! (`monk_view::layout`), so the page runs no script of its own. A
//! Cypher box picks the notes (a statement returning `id`, or the name of
//! a query in `[queries]`), optionally around one note. Wheel or buttons
//! zoom, dragging the background pans, a click opens a note
//! (Ctrl/Cmd+click: in a new tab).

use std::rc::Rc;

use dioxus::prelude::*;
use monk_app::graph::{GraphQuery, Laid, NodeKind, SIZE};

use crate::actions;
use crate::session::Session;
use crate::state::Ui;

const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 8.0;

/// How far the view is zoomed and where it looks.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Camera {
    zoom: f64,
    /// The top left corner shown, in layout units.
    x: f64,
    y: f64,
}

impl Camera {
    const HOME: Camera = Camera {
        zoom: 1.0,
        x: 0.0,
        y: 0.0,
    };

    fn width(self) -> f64 {
        SIZE / self.zoom
    }

    /// Zoomed by `factor` about the middle of the view.
    fn zoomed(self, factor: f64) -> Camera {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let (mx, my) = (self.x + self.width() / 2.0, self.y + self.width() / 2.0);
        let w = SIZE / zoom;
        Camera {
            zoom,
            x: mx - w / 2.0,
            y: my - w / 2.0,
        }
    }
}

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
    let mut hovered = use_signal(|| None::<usize>);
    // Dragging: the pointer's last position, and the drawing's width on
    // screen (to turn pixels into layout units).
    let mut drag = use_signal(|| None::<(f64, f64)>);
    let mut screen_width = use_signal(|| 800.0f64);
    let mut svg = use_signal(|| None::<Rc<MountedData>>);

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
                    hovered.set(None);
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
    let cam = camera();
    let view_box = format!(
        "{:.1} {:.1} {:.1} {:.1}",
        cam.x,
        cam.y,
        cam.width(),
        cam.width()
    );
    // Labels and dots keep their size on screen while zooming.
    let unit = 1.0 / cam.zoom;

    let body = match result() {
        None => rsx! { div { class: "muted", "Loading the graph..." } },
        Some(Err(e)) => rsx! { div { class: "error-box", "{e}" } },
        Some(Ok(g)) => {
            let hot = hovered();
            let near = |i: usize| {
                hot.is_some_and(|h| {
                    h == i
                        || g.edges
                            .iter()
                            .any(|e| (e.from == h && e.to == i) || (e.to == h && e.from == i))
                })
            };
            let count = g.nodes.iter().filter(|n| n.kind == NodeKind::Note).count();
            rsx! {
                div { class: "graph-count muted",
                    "{count} notes, {g.edges.len()} links"
                    if g.truncated { " (cut at the limit)" }
                }
                svg {
                    class: if drag().is_some() { "graph dragging" } else { "graph" },
                    view_box: "{view_box}",
                    "aria-label": "Graph of notes",
                    onmounted: move |e| svg.set(Some(e.data())),
                    onwheel: move |e| {
                        e.prevent_default();
                    // The board's own zoom, not the window's (Ctrl+scroll).
                    e.stop_propagation();
                        let dy = e.delta().strip_units().y;
                        camera.set(camera().zoomed(if dy < 0.0 { 1.15 } else { 1.0 / 1.15 }));
                    },
                    onmousedown: move |e| {
                        let p = e.client_coordinates();
                        drag.set(Some((p.x, p.y)));
                        if let Some(el) = svg() {
                            spawn(async move {
                                if let Ok(r) = el.get_client_rect().await
                                    && r.width() > 0.0
                                {
                                    screen_width.set(r.width());
                                }
                            });
                        }
                    },
                    onmousemove: move |e| {
                        if let Some((x0, y0)) = drag() {
                            let p = e.client_coordinates();
                            let c = camera();
                            let per_px = c.width() / screen_width();
                            camera.set(Camera { x: c.x - (p.x - x0) * per_px, y: c.y - (p.y - y0) * per_px, ..c });
                            drag.set(Some((p.x, p.y)));
                        }
                    },
                    onmouseup: move |_| drag.set(None),
                    onmouseleave: move |_| drag.set(None),
                    for (i, e) in g.edges.iter().enumerate() {
                        {
                            let (a, b) = (&g.nodes[e.from], &g.nodes[e.to]);
                            let class = match (hot.is_some_and(|h| h == e.from || h == e.to), e.kind.as_str()) {
                                (true, _) => "gedge hot",
                                (false, "tag") => "gedge tag",
                                _ => "gedge",
                            };
                            rsx! {
                                line {
                                    key: "e{i}",
                                    class,
                                    x1: "{a.x:.1}", y1: "{a.y:.1}", x2: "{b.x:.1}", y2: "{b.y:.1}",
                                    stroke_width: "{unit:.3}",
                                }
                            }
                        }
                    }
                    for (i, n) in g.nodes.iter().enumerate() {
                        {
                            let r = (4.0 + (n.degree as f64).sqrt() * 2.0) * unit;
                            let kind = match n.kind {
                                NodeKind::Note => "note",
                                NodeKind::Missing => "missing",
                                NodeKind::Tag => "tag",
                            };
                            let mut class = format!("gnode {kind}");
                            if Some(i) == g.center {
                                class.push_str(" center");
                            }
                            if hot.is_some() {
                                class.push_str(if near(i) { " hot" } else { " dim" });
                            }
                            let path = n.path.clone();
                            let s = s.clone();
                            let label_y = n.y + r + 11.0 * unit;
                            rsx! {
                                g {
                                    key: "{n.key}",
                                    class,
                                    onmouseenter: move |_| hovered.set(Some(i)),
                                    onmouseleave: move |_| hovered.set(None),
                                    onmousedown: move |e| e.stop_propagation(),
                                    onclick: move |e| {
                                        if let Some(p) = &path {
                                            let m = e.modifiers();
                                            if m.ctrl() || m.meta() {
                                                actions::open_in_tab(&s, ui, p);
                                            } else {
                                                actions::open(&s, ui, p);
                                            }
                                        }
                                    },
                                    circle { cx: "{n.x:.1}", cy: "{n.y:.1}", r: "{r:.2}", stroke_width: "{unit:.3}" }
                                    text {
                                        x: "{n.x:.1}", y: "{label_y:.1}",
                                        font_size: "{11.0 * unit:.2}",
                                        text_anchor: "middle",
                                        "{n.label}"
                                    }
                                }
                            }
                        }
                    }
                }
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
                span { class: "graph-zoom",
                    button { class: "link-button", title: "Zoom in", onclick: move |_| camera.set(camera().zoomed(1.25)), "+" }
                    button { class: "link-button", title: "Zoom out", onclick: move |_| camera.set(camera().zoomed(0.8)), "\u{2212}" }
                    button { class: "link-button", title: "Fit", onclick: move |_| camera.set(Camera::HOME), "Fit" }
                }
            }
            {body}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_middle_and_stays_in_bounds() {
        let c = Camera::HOME.zoomed(2.0);
        assert_eq!(c.zoom, 2.0);
        assert_eq!(
            (c.x + c.width() / 2.0, c.y + c.width() / 2.0),
            (SIZE / 2.0, SIZE / 2.0)
        );
        assert_eq!(Camera::HOME.zoomed(100.0).zoom, MAX_ZOOM);
        assert_eq!(Camera::HOME.zoomed(0.01).zoom, MIN_ZOOM);
    }
}
