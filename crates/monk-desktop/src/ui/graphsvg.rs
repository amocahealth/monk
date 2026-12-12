//! A laid-out graph drawn as SVG, shared by the graph view and the
//! citation graph: the wheel or the buttons zoom, dragging the background
//! pans, hovering a node lights its edges, and a click opens its note
//! (Ctrl/Cmd+click: in a new tab). Positions come from Rust
//! (`monk_view::layout`); the page runs no script of its own.

use std::rc::Rc;

use dioxus::prelude::*;
use monk_app::graph::{Laid, NodeKind, SIZE};

use crate::actions;
use crate::session::Session;
use crate::state::Ui;

const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 8.0;

/// How far the view is zoomed and where it looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Camera {
    pub zoom: f64,
    /// The top left corner shown, in layout units.
    pub x: f64,
    pub y: f64,
}

impl Camera {
    pub(crate) const HOME: Camera = Camera {
        zoom: 1.0,
        x: 0.0,
        y: 0.0,
    };

    pub(crate) fn width(self) -> f64 {
        SIZE / self.zoom
    }

    /// Zoomed by `factor` about the middle of the view.
    pub(crate) fn zoomed(self, factor: f64) -> Camera {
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

/// A graph to draw. `weights`, when given, holds one weight per edge (a
/// co-citation count): heavier edges are drawn thicker and labelled.
/// `camera` is the caller's, so its zoom buttons and a new graph can move it.
#[component]
pub(crate) fn GraphCanvas(
    laid: Laid,
    camera: Signal<Camera>,
    #[props(default)] weights: Vec<usize>,
    #[props(default)] label: String,
    /// The node to ring (the focused source), by key.
    #[props(default)]
    focus: Option<String>,
    /// Called with a node's path on a plain click instead of opening it.
    #[props(default)]
    on_pick: Option<EventHandler<String>>,
) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut camera = camera;
    let mut hovered = use_signal(|| None::<usize>);
    // Dragging: the pointer's last position, and the drawing's width on
    // screen (to turn pixels into layout units).
    let mut drag = use_signal(|| None::<(f64, f64)>);
    let mut screen_width = use_signal(|| 800.0f64);
    let mut svg = use_signal(|| None::<Rc<MountedData>>);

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
    let g = laid;
    let hot = hovered();
    let near = |i: usize| {
        hot.is_some_and(|h| {
            h == i
                || g.edges
                    .iter()
                    .any(|e| (e.from == h && e.to == i) || (e.to == h && e.from == i))
        })
    };
    let heaviest = weights.iter().copied().max().unwrap_or(1).max(1) as f64;
    let label = if label.is_empty() {
        "Graph of notes".to_owned()
    } else {
        label
    };
    rsx! {
        svg {
            class: if drag().is_some() { "graph dragging" } else { "graph" },
            view_box: "{view_box}",
            "aria-label": "{label}",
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
                    let w = weights.get(i).copied().unwrap_or(1);
                    let width = unit * (1.0 + 3.0 * (w as f64 - 1.0) / heaviest);
                    let (mx, my) = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                    rsx! {
                        line {
                            key: "e{i}",
                            class,
                            x1: "{a.x:.1}", y1: "{a.y:.1}", x2: "{b.x:.1}", y2: "{b.y:.1}",
                            stroke_width: "{width:.3}",
                        }
                        if w > 1 {
                            text {
                                key: "w{i}",
                                class: "gweight",
                                x: "{mx:.1}", y: "{my:.1}",
                                font_size: "{9.0 * unit:.2}",
                                text_anchor: "middle",
                                "{w}"
                            }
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
                    if Some(i) == g.center || focus.as_deref() == Some(n.key.as_str()) {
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
                                    } else if let Some(pick) = on_pick {
                                        pick.call(p.clone());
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

/// Zoom in, out, and back to the whole graph.
#[component]
pub(crate) fn ZoomButtons(camera: Signal<Camera>) -> Element {
    let mut camera = camera;
    rsx! {
        span { class: "graph-zoom",
            button { class: "link-button", title: "Zoom in", onclick: move |_| camera.set(camera().zoomed(1.25)), "+" }
            button { class: "link-button", title: "Zoom out", onclick: move |_| camera.set(camera().zoomed(0.8)), "\u{2212}" }
            button { class: "link-button", title: "Fit", onclick: move |_| camera.set(Camera::HOME), "Fit" }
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
