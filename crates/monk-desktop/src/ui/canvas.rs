//! The canvas editor: a `.canvas` board drawn as positioned cards over an
//! SVG of its edges, panned and zoomed with a CSS transform. Drag a card
//! to move it (a group takes what is inside it), its corner to resize
//! it; double-click a text card or a group to write in it. Shift+click
//! picks more than one card: **Connect** joins two, **Group** boxes them.
//! Every finished change is saved at once (`actions::canvas_edit`), so
//! the board on disk is always what you see. The edits themselves are in
//! `monk_app::canvas`.

use dioxus::prelude::*;
use monk_app::canvas::{self, CanvasDoc, MIN_HEIGHT, MIN_WIDTH, anchor};
use monk_editor::path::{base_name, is_image};
use monk_editor::render::render_at;
use monk_vault::canvas::CanvasNode;

use crate::actions;
use crate::session::Session;
use crate::state::{Ui, View};
use crate::ui::markdown::{Cx, nodes};

const MIN_ZOOM: f64 = 0.2;
const MAX_ZOOM: f64 = 3.0;

/// A pointer drag in progress: where it started and where it is now, in
/// screen pixels.
#[derive(Debug, Clone, PartialEq)]
enum Drag {
    Pan {
        last: (f64, f64),
    },
    Move {
        id: String,
        from: (f64, f64),
        to: (f64, f64),
    },
    Resize {
        id: String,
        from: (f64, f64),
        to: (f64, f64),
    },
}

/// The view: board units to screen pixels are `p * zoom + (x, y)`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Camera {
    zoom: f64,
    x: f64,
    y: f64,
}

impl Camera {
    /// The board's top left corner a little in from the view's.
    fn fit(doc: &CanvasDoc) -> Camera {
        let rects: Vec<_> = doc.canvas.nodes.iter().map(CanvasNode::rect).collect();
        if rects.is_empty() {
            return Camera {
                zoom: 1.0,
                x: 40.0,
                y: 40.0,
            };
        }
        let x0 = rects.iter().map(|r| r.0).fold(f64::MAX, f64::min);
        let y0 = rects.iter().map(|r| r.1).fold(f64::MAX, f64::min);
        let x1 = rects.iter().map(|r| r.0 + r.2).fold(f64::MIN, f64::max);
        let zoom = (900.0 / (x1 - x0).max(1.0)).clamp(MIN_ZOOM, 1.0);
        Camera {
            zoom,
            x: 40.0 - x0 * zoom,
            y: 40.0 - y0 * zoom,
        }
    }

    /// Zoomed by `factor` about the screen point `(px, py)`.
    fn zoomed(self, factor: f64, (px, py): (f64, f64)) -> Camera {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let k = zoom / self.zoom;
        Camera {
            zoom,
            x: px - (px - self.x) * k,
            y: py - (py - self.y) * k,
        }
    }

    /// A screen point in board units.
    fn to_board(self, (px, py): (f64, f64)) -> (f64, f64) {
        ((px - self.x) / self.zoom, (py - self.y) / self.zoom)
    }
}

/// A node's rectangle as drawn now: moved or resized by a drag in
/// progress (a group's drag moves what is inside it too).
fn shown_rect(
    n: &CanvasNode,
    drag: &Option<Drag>,
    zoom: f64,
    doc: &CanvasDoc,
) -> (f64, f64, f64, f64) {
    let (x, y, w, h) = n.rect();
    match drag {
        Some(Drag::Move { id, from, to }) => {
            let moving = *id == n.id
                || doc.canvas.node(id).is_some_and(|g| {
                    let r = g.rect();
                    g.kind == "group"
                        && x >= r.0
                        && y >= r.1
                        && x + w <= r.0 + r.2
                        && y + h <= r.1 + r.3
                });
            if moving {
                // Rounded as `move_node` rounds: the move, not the place.
                (
                    x + ((to.0 - from.0) / zoom).round(),
                    y + ((to.1 - from.1) / zoom).round(),
                    w,
                    h,
                )
            } else {
                (x, y, w, h)
            }
        }
        Some(Drag::Resize { id, from, to }) if *id == n.id => (
            x,
            y,
            (w + (to.0 - from.0) / zoom).round().max(MIN_WIDTH),
            (h + (to.1 - from.1) / zoom).round().max(MIN_HEIGHT),
        ),
        _ => (x, y, w, h),
    }
}

/// The class for a JSON Canvas colour: a preset (`"1"`..`"6"`) or none.
fn color_class(color: Option<&str>) -> &'static str {
    match color {
        Some("1") => " c1",
        Some("2") => " c2",
        Some("3") => " c3",
        Some("4") => " c4",
        Some("5") => " c5",
        Some("6") => " c6",
        _ => "",
    }
}

/// A `#rrggbb` colour as an inline border colour.
fn color_style(color: Option<&str>) -> String {
    match color {
        Some(c)
            if c.len() == 7
                && c.starts_with('#')
                && c[1..].chars().all(|d| d.is_ascii_hexdigit()) =>
        {
            format!(" border-color: {c};")
        }
        _ => String::new(),
    }
}

#[component]
pub fn CanvasView() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let View::Canvas(doc) = ui.view.read().clone() else {
        return rsx! {};
    };
    let mut camera = use_signal(|| Camera::fit(&doc));
    let mut drag = use_signal(|| None::<Drag>);
    let mut selected = use_signal(Vec::<String>::new);
    let mut writing = use_signal(|| None::<String>);
    let mut typed = use_signal(String::new);
    let mut adding = use_signal(String::new);
    // The stage's top left on screen, to zoom about the pointer.
    let mut origin = use_signal(|| (0.0f64, 0.0f64));
    // Another canvas in this view: start over.
    let mut shown_path = use_signal(|| doc.path.clone());
    if *shown_path.peek() != doc.path {
        shown_path.set(doc.path.clone());
        camera.set(Camera::fit(&doc));
        selected.set(Vec::new());
        writing.set(None);
    }

    let cam = camera();
    let d = drag();
    let picked = selected();
    let notes = ui.notes.read().clone();

    // The end of a drag: what it did becomes an edit.
    let s_up = s.clone();
    let finish = move || {
        let Some(done) = drag.take() else { return };
        let zoom = camera.peek().zoom;
        match done {
            Drag::Move { id, from, to } => {
                let (dx, dy) = ((to.0 - from.0) / zoom, (to.1 - from.1) / zoom);
                actions::canvas_edit(&s_up, ui, |c| canvas::move_node(c, &id, dx, dy));
            }
            Drag::Resize { id, from, to } => {
                let (dx, dy) = ((to.0 - from.0) / zoom, (to.1 - from.1) / zoom);
                actions::canvas_edit(&s_up, ui, |c| {
                    let (_, _, w, h) = c.node(&id).map_or((0.0, 0.0, 0.0, 0.0), CanvasNode::rect);
                    canvas::resize_node(c, &id, w + dx, h + dy)
                });
            }
            Drag::Pan { .. } => {}
        }
    };
    let (mut finish_up, mut finish_leave) = (finish.clone(), finish);

    // Board point at the middle of a typical view, for new cards.
    let middle = cam.to_board((450.0, 300.0));
    let (s_add, s_file, s_del, s_link, s_group, s_key) = (
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
    );
    let mut remove_picked = move |s: &Session| {
        let ids = selected.peek().clone();
        actions::canvas_edit(s, ui, |c| {
            ids.iter()
                .fold(false, |any, id| canvas::remove(c, id) | any)
        });
        selected.set(Vec::new());
    };
    let mut remove_key = remove_picked;
    let one_edge = match picked.as_slice() {
        [id] => doc.canvas.edges.iter().find(|e| &e.id == id).cloned(),
        _ => None,
    };
    let picked_nodes: Vec<String> = picked
        .iter()
        .filter(|id| doc.canvas.node(id).is_some())
        .cloned()
        .collect();

    let transform = format!(
        "transform: translate({:.1}px, {:.1}px) scale({:.4});",
        cam.x, cam.y, cam.zoom
    );

    rsx! {
        div { class: "canvas-view",
            div { class: "canvas-tools",
                span { class: "note-title canvas-title", "{base_name(&doc.path).trim_end_matches(\".canvas\")}" }
                button {
                    onclick: move |_| {
                        let mut id = None;
                        actions::canvas_edit(&s_add, ui, |c| {
                            id = Some(canvas::add_text(c, middle.0, middle.1, "", actions::id_seed()));
                            true
                        });
                        if let Some(id) = id {
                            selected.set(vec![id.clone()]);
                            typed.set(String::new());
                            writing.set(Some(id));
                        }
                    },
                    "Add card"
                }
                input {
                    class: "canvas-add-file",
                    r#type: "text",
                    list: "canvas-files",
                    placeholder: "Add a note or file",
                    "aria-label": "File to add",
                    oninput: move |e| adding.set(e.value()),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter {
                            let path = adding.peek().trim().to_owned();
                            let known = actions::find_file(ui, &path).or_else(|| s_file.app.resolve(&path));
                            match known {
                                Some(p) => actions::canvas_edit(&s_file, ui, |c| {
                                    canvas::add_file(c, middle.0, middle.1, &p, actions::id_seed());
                                    true
                                }),
                                None => ui.error(format!("no file {path} in the vault")),
                            }
                        }
                    },
                }
                datalist { id: "canvas-files",
                    for n in notes.iter().take(500) {
                        option { key: "{n.path}", value: "{n.path}" }
                    }
                }
                button {
                    disabled: picked_nodes.len() != 2,
                    title: "Shift+click two cards, then connect them",
                    onclick: {
                        let ids = picked_nodes.clone();
                        move |_| if let [a, b] = ids.as_slice() {
                            let (a, b) = (a.clone(), b.clone());
                            actions::canvas_edit(&s_link, ui, |c| canvas::connect(c, &a, &b, actions::id_seed()).is_some());
                        }
                    },
                    "Connect"
                }
                button {
                    disabled: picked_nodes.is_empty(),
                    title: "Put the picked cards in a group",
                    onclick: {
                        let ids = picked_nodes.clone();
                        move |_| {
                            let ids = ids.clone();
                            actions::canvas_edit(&s_group, ui, |c| canvas::add_group(c, &ids, "Group", actions::id_seed()).is_some());
                        }
                    },
                    "Group"
                }
                select {
                    "aria-label": "Colour",
                    disabled: picked.is_empty(),
                    onchange: {
                        let s = s.clone();
                        move |e: FormEvent| {
                            let v = e.value();
                            let ids = selected.peek().clone();
                            let color = (!v.is_empty()).then_some(v);
                            actions::canvas_edit(&s, ui, |c| {
                                ids.iter().fold(false, |any, id| canvas::set_color(c, id, color.as_deref()) | any)
                            });
                        }
                    },
                    option { value: "", "Colour" }
                    for (k, name) in [("1", "Red"), ("2", "Orange"), ("3", "Yellow"), ("4", "Green"), ("5", "Cyan"), ("6", "Purple")] {
                        option { key: "{k}", value: "{k}", "{name}" }
                    }
                }
                if let Some(edge) = one_edge {
                    input {
                        key: "{edge.id}",
                        class: "canvas-edge-label",
                        r#type: "text",
                        placeholder: "Link label",
                        "aria-label": "Link label",
                        initial_value: "{edge.label.clone().unwrap_or_default()}",
                        onchange: {
                            let s = s.clone();
                            let id = edge.id.clone();
                            move |e: FormEvent| actions::canvas_edit(&s, ui, |c| canvas::set_edge_label(c, &id, &e.value()))
                        },
                    }
                }
                button { class: "danger", disabled: picked.is_empty(), onclick: move |_| remove_picked(&s_del), "Delete" }
                span { class: "graph-zoom",
                    button { class: "link-button", title: "Zoom in", onclick: move |_| camera.set(camera().zoomed(1.25, (450.0, 300.0))), "+" }
                    button { class: "link-button", title: "Zoom out", onclick: move |_| camera.set(camera().zoomed(0.8, (450.0, 300.0))), "\u{2212}" }
                    button {
                        class: "link-button",
                        title: "Fit",
                        onclick: {
                            let doc = doc.clone();
                            move |_| camera.set(Camera::fit(&doc))
                        },
                        "Fit"
                    }
                }
            }
            div {
                class: if matches!(d, Some(Drag::Pan { .. })) { "canvas-stage panning" } else { "canvas-stage" },
                tabindex: "0",
                "aria-label": "Canvas",
                onmounted: move |e| async move {
                    if let Ok(r) = e.data().get_client_rect().await {
                        origin.set((r.origin.x, r.origin.y));
                    }
                },
                onmousedown: move |e| {
                    let p = e.client_coordinates();
                    drag.set(Some(Drag::Pan { last: (p.x, p.y) }));
                    selected.set(Vec::new());
                },
                onmousemove: move |e| {
                    let p = e.client_coordinates();
                    let p = (p.x, p.y);
                    match drag() {
                        Some(Drag::Pan { last }) => {
                            let c = camera();
                            camera.set(Camera { x: c.x + p.0 - last.0, y: c.y + p.1 - last.1, ..c });
                            drag.set(Some(Drag::Pan { last: p }));
                        }
                        Some(Drag::Move { id, from, .. }) => drag.set(Some(Drag::Move { id, from, to: p })),
                        Some(Drag::Resize { id, from, .. }) => drag.set(Some(Drag::Resize { id, from, to: p })),
                        None => {}
                    }
                },
                onmouseup: move |_| finish_up(),
                onmouseleave: move |_| finish_leave(),
                onwheel: move |e| {
                    e.prevent_default();
                    // The board's own zoom, not the window's (Ctrl+scroll).
                    e.stop_propagation();
                    let p = e.client_coordinates();
                    let (ox, oy) = origin();
                    let dy = e.delta().strip_units().y;
                    camera.set(camera().zoomed(if dy < 0.0 { 1.1 } else { 1.0 / 1.1 }, (p.x - ox, p.y - oy)));
                },
                onkeydown: move |e| {
                    let typing = writing.peek().is_some();
                    if !typing && matches!(e.key(), Key::Delete | Key::Backspace) && !selected.peek().is_empty() {
                        e.prevent_default();
                        remove_key(&s_key);
                    }
                },
                div { class: "canvas-world", style: "{transform}",
                    Edges {
                        doc: doc.clone(),
                        drag: d.clone(),
                        zoom: cam.zoom,
                        picked: picked.clone(),
                        on_pick: move |id: String| selected.set(vec![id]),
                    }
                    for (i, n) in doc.canvas.nodes.iter().enumerate() {
                        CardView {
                            key: "{i}:{n.id}",
                            node: n.clone(),
                            rect: shown_rect(n, &d, cam.zoom, &doc),
                            picked: picked.contains(&n.id),
                            writing: writing().as_deref() == Some(n.id.as_str()),
                            on_pick: move |(id, more): (String, bool)| {
                                let mut sel = selected.write();
                                if more {
                                    if let Some(i) = sel.iter().position(|x| *x == id) {
                                        sel.remove(i);
                                    } else {
                                        sel.push(id);
                                    }
                                } else if !sel.contains(&id) {
                                    *sel = vec![id];
                                }
                            },
                            on_drag: move |(id, p, resize): (String, (f64, f64), bool)| {
                                drag.set(Some(if resize {
                                    Drag::Resize { id, from: p, to: p }
                                } else {
                                    Drag::Move { id, from: p, to: p }
                                }));
                            },
                            on_write: move |(id, text): (String, String)| {
                                typed.set(text);
                                writing.set(Some(id));
                            },
                            on_written: {
                                let s = s.clone();
                                move |(id, done): (String, bool)| {
                                    writing.set(None);
                                    if done {
                                        let text = typed.peek().clone();
                                        actions::canvas_edit(&s, ui, |c| canvas::set_text(c, &id, &text));
                                    }
                                }
                            },
                            on_typed: move |t: String| typed.set(t),
                        }
                    }
                }
            }
        }
    }
}

/// The edges, as lines between the cards' sides with an arrowhead where
/// the edge says so, and their labels. A wide invisible line over each
/// takes the clicks.
#[component]
fn Edges(
    doc: CanvasDoc,
    drag: Option<Drag>,
    zoom: f64,
    picked: Vec<String>,
    on_pick: EventHandler<String>,
) -> Element {
    let rect_of = |id: &str| {
        doc.canvas
            .node(id)
            .map(|n| shown_rect(n, &drag, zoom, &doc))
    };
    rsx! {
        svg { class: "canvas-edges", width: "1", height: "1",
            // Keyed by place as well as id: a hand-edited file can repeat an id.
            for (i, e) in doc.canvas.edges.iter().enumerate() {
                {
                    match (rect_of(&e.from_node), rect_of(&e.to_node)) {
                        (Some(a), Some(b)) => {
                            let ca = (a.0 + a.2 / 2.0, a.1 + a.3 / 2.0);
                            let cb = (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0);
                            let p = anchor(a, e.from_side.as_deref(), cb);
                            let q = anchor(b, e.to_side.as_deref(), ca);
                            let arrow_at_end = e.to_end.as_deref() != Some("none");
                            let arrow_at_start = e.from_end.as_deref() == Some("arrow");
                            let head = |tip: (f64, f64), tail: (f64, f64)| {
                                let (dx, dy) = (tip.0 - tail.0, tip.1 - tail.1);
                                let len = (dx * dx + dy * dy).sqrt().max(1e-9);
                                let (ux, uy) = (dx / len, dy / len);
                                let (bx, by) = (tip.0 - ux * 12.0, tip.1 - uy * 12.0);
                                format!(
                                    "{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}",
                                    tip.0, tip.1, bx - uy * 6.0, by + ux * 6.0, bx + uy * 6.0, by - ux * 6.0
                                )
                            };
                            let mid = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
                            let class = format!(
                                "cedge{}{}",
                                color_class(e.color.as_deref()),
                                if picked.contains(&e.id) { " picked" } else { "" }
                            );
                            let id = e.id.clone();
                            rsx! {
                                g { key: "{i}:{e.id}", class,
                                    line { x1: "{p.0:.1}", y1: "{p.1:.1}", x2: "{q.0:.1}", y2: "{q.1:.1}" }
                                    if arrow_at_end { polygon { points: "{head(q, p)}" } }
                                    if arrow_at_start { polygon { points: "{head(p, q)}" } }
                                    line {
                                        class: "cedge-hit",
                                        x1: "{p.0:.1}", y1: "{p.1:.1}", x2: "{q.0:.1}", y2: "{q.1:.1}",
                                        onmousedown: move |ev| ev.stop_propagation(),
                                        onclick: move |_| on_pick.call(id.clone()),
                                    }
                                    if let Some(label) = &e.label {
                                        text { x: "{mid.0:.1}", y: "{mid.1 - 6.0:.1}", text_anchor: "middle", "{label}" }
                                    }
                                }
                            }
                        }
                        _ => rsx! {},
                    }
                }
            }
        }
    }
}

#[component]
#[allow(clippy::too_many_arguments)]
fn CardView(
    node: CanvasNode,
    rect: (f64, f64, f64, f64),
    picked: bool,
    writing: bool,
    on_pick: EventHandler<(String, bool)>,
    on_drag: EventHandler<(String, (f64, f64), bool)>,
    on_write: EventHandler<(String, String)>,
    on_written: EventHandler<(String, bool)>,
    on_typed: EventHandler<String>,
) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let (x, y, w, h) = rect;
    let class = format!(
        "cnode {}{}{}",
        node.kind,
        color_class(node.color.as_deref()),
        if picked { " picked" } else { "" }
    );
    let style = format!(
        "left: {x}px; top: {y}px; width: {w}px; height: {h}px;{}",
        color_style(node.color.as_deref())
    );
    let id = node.id.clone();
    let (id_down, id_dbl, id_resize) = (id.clone(), id.clone(), id.clone());
    let editable = matches!(node.kind.as_str(), "text" | "group");
    let start_text = match node.kind.as_str() {
        "group" => node.label.clone().unwrap_or_default(),
        _ => node.text.clone().unwrap_or_default(),
    };
    let body = if writing {
        let (id_blur, id_key) = (id.clone(), id.clone());
        rsx! {
            textarea {
                class: "cnode-write",
                "aria-label": "Card text",
                initial_value: "{start_text}",
                onmounted: move |e| async move { _ = e.set_focus(true).await; },
                onmousedown: move |e| e.stop_propagation(),
                oninput: move |e| on_typed.call(e.value()),
                onkeydown: move |e| {
                    e.stop_propagation();
                    if e.key() == Key::Escape {
                        on_written.call((id_key.clone(), false));
                    }
                },
                onblur: move |_| on_written.call((id_blur.clone(), true)),
            }
        }
    } else {
        match node.kind.as_str() {
            "text" => {
                let text = node.text.clone().unwrap_or_default();
                let cx = Cx {
                    depth: 1,
                    ..Cx::new(s.clone(), ui)
                };
                rsx! { div { class: "cnode-body", {nodes(&render_at(&text, 0), &cx)} } }
            }
            "file" => {
                let path = node.file.clone().unwrap_or_default();
                let open = path.clone();
                let s_open = s.clone();
                let inner = if is_image(&path) {
                    match actions::image_url(&s, ui, &path) {
                        Some(url) => {
                            rsx! { img { class: "cnode-image", src: "{url}", alt: "{path}" } }
                        }
                        None => rsx! { div { class: "muted", "{path}" } },
                    }
                } else {
                    match s.app.preview(&path, 12) {
                        Some(p) => {
                            let cx = Cx {
                                depth: 1,
                                this: Some(p.path.clone()),
                                ..Cx::new(s.clone(), ui)
                            };
                            rsx! { {nodes(&render_at(&p.text, 0), &cx)} }
                        }
                        None => rsx! { div { class: "muted", "Not in the vault: {path}" } },
                    }
                };
                rsx! {
                    div {
                        class: "cnode-head",
                        title: "Open {path}",
                        ondoubleclick: move |e| {
                            e.stop_propagation();
                            actions::open_in_tab(&s_open, ui, &open);
                        },
                        "{base_name(&path)}"
                    }
                    div { class: "cnode-body", {inner} }
                }
            }
            "link" => {
                let url = node.url.clone().unwrap_or_default();
                rsx! { div { class: "cnode-body", span { class: "muted", "Link: " } "{url}" } }
            }
            "group" => {
                rsx! { div { class: "cnode-label", "{node.label.clone().unwrap_or_default()}" } }
            }
            other => rsx! { div { class: "cnode-body muted", "{other}" } },
        }
    };
    rsx! {
        div {
            class,
            style,
            onmousedown: move |e| {
                e.stop_propagation();
                let m = e.modifiers();
                on_pick.call((id_down.clone(), m.shift()));
                let p = e.client_coordinates();
                on_drag.call((id_down.clone(), (p.x, p.y), false));
            },
            ondoubleclick: move |e| {
                if editable {
                    e.stop_propagation();
                    on_write.call((id_dbl.clone(), start_text.clone()));
                }
            },
            {body}
            div {
                class: "cnode-resize",
                title: "Drag to resize",
                onmousedown: move |e| {
                    e.stop_propagation();
                    let p = e.client_coordinates();
                    on_drag.call((id_resize.clone(), (p.x, p.y), true));
                },
            }
        }
    }
}
