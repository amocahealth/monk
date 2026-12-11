//! Editing a JSON Canvas (`.canvas`): cards moved, resized, added,
//! connected, recoloured, written and removed. The edits work on a
//! [`Canvas`] in memory; [`App::save_canvas`] writes the result through
//! the same hash-checked save as a note, so a canvas changed elsewhere in
//! the meantime is never overwritten. Keys Monk does not know stay as
//! they were.

use monk_vault::Saved;
use monk_vault::canvas::{Canvas, CanvasEdge, CanvasNode};
use serde_json::{Map, Number};

use crate::{App, AppError};

/// The narrowest a card can be made.
pub const MIN_WIDTH: f64 = 80.0;
/// The shortest a card can be made.
pub const MIN_HEIGHT: f64 = 40.0;

/// A canvas as read, with the hash its save must match.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasDoc {
    /// Vault path of the canvas.
    pub path: String,
    /// The canvas as parsed.
    pub canvas: Canvas,
    /// Hash of the file as read.
    pub hash: String,
}

impl App {
    /// Read and parse the canvas at `path`.
    pub fn canvas(&self, path: &str) -> Result<CanvasDoc, AppError> {
        let doc = self.read(path)?;
        let canvas = Canvas::parse(&doc.text)
            .map_err(|e| AppError::Invalid(format!("{path} is not a JSON Canvas: {e}")))?;
        Ok(CanvasDoc {
            path: doc.path,
            canvas,
            hash: doc.hash,
        })
    }

    /// Write `doc.canvas` over the file, if it is still the one read.
    pub fn save_canvas(&self, doc: &CanvasDoc) -> Result<Saved, AppError> {
        self.save(&doc.path, Some(&doc.hash), &doc.canvas.to_json())
    }
}

/// A number as Obsidian writes it: whole numbers without `.0`.
fn num(v: f64) -> Number {
    let r = v.round();
    if (v - r).abs() < 1e-9 && r.abs() < 9e15 {
        Number::from(r as i64)
    } else {
        Number::from_f64(v).unwrap_or_else(|| Number::from(0))
    }
}

fn set_rect(n: &mut CanvasNode, x: f64, y: f64, w: f64, h: f64) {
    n.x = num(x);
    n.y = num(y);
    n.width = num(w);
    n.height = num(h);
}

/// `inner` lies wholly inside `outer`.
fn inside(inner: (f64, f64, f64, f64), outer: (f64, f64, f64, f64)) -> bool {
    inner.0 >= outer.0
        && inner.1 >= outer.1
        && inner.0 + inner.2 <= outer.0 + outer.2
        && inner.1 + inner.3 <= outer.1 + outer.3
}

/// Move node `id` by `(dx, dy)`, rounded to whole units. A group takes
/// the nodes inside it along.
pub fn move_node(c: &mut Canvas, id: &str, dx: f64, dy: f64) -> bool {
    let Some(node) = c.node(id) else { return false };
    let (dx, dy) = (dx.round(), dy.round());
    if dx == 0.0 && dy == 0.0 {
        return false;
    }
    let outer = node.rect();
    let group = node.kind == "group";
    for n in &mut c.nodes {
        let r = n.rect();
        if n.id == id || (group && inside(r, outer)) {
            set_rect(n, r.0 + dx, r.1 + dy, r.2, r.3);
        }
    }
    true
}

/// Give node `id` a new size (whole units, not below the minimum).
pub fn resize_node(c: &mut Canvas, id: &str, width: f64, height: f64) -> bool {
    let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) else {
        return false;
    };
    let (x, y, w0, h0) = n.rect();
    let (w, h) = (width.round().max(MIN_WIDTH), height.round().max(MIN_HEIGHT));
    if (w, h) == (w0, h0) {
        return false;
    }
    set_rect(n, x, y, w, h);
    true
}

/// An id no node or edge of `c` has: 16 hex digits, as Obsidian makes.
pub fn new_id(c: &Canvas, seed: u64) -> String {
    let mut x = seed ^ 0x9e37_79b9_7f4a_7c15;
    loop {
        // splitmix64: spreads a counter or a clock reading over 64 bits.
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let id = format!("{z:016x}");
        if !c.nodes.iter().any(|n| n.id == id) && !c.edges.iter().any(|e| e.id == id) {
            return id;
        }
    }
}

fn blank(id: String, kind: &str, x: f64, y: f64, w: f64, h: f64) -> CanvasNode {
    let mut n = CanvasNode {
        id,
        kind: kind.to_owned(),
        x: num(0.0),
        y: num(0.0),
        width: num(0.0),
        height: num(0.0),
        color: None,
        text: None,
        file: None,
        subpath: None,
        url: None,
        label: None,
        extra: Map::new(),
    };
    set_rect(&mut n, x, y, w, h);
    n
}

/// A text card centered on `(x, y)`; its id.
pub fn add_text(c: &mut Canvas, x: f64, y: f64, text: &str, seed: u64) -> String {
    let id = new_id(c, seed);
    let mut n = blank(id.clone(), "text", x - 125.0, y - 60.0, 250.0, 120.0);
    n.text = Some(text.to_owned());
    c.nodes.push(n);
    id
}

/// A card showing vault file `path`, centered on `(x, y)`; its id.
pub fn add_file(c: &mut Canvas, x: f64, y: f64, path: &str, seed: u64) -> String {
    let id = new_id(c, seed);
    let mut n = blank(id.clone(), "file", x - 200.0, y - 150.0, 400.0, 300.0);
    n.file = Some(path.to_owned());
    c.nodes.push(n);
    id
}

/// A group around nodes `ids` (with a margin), drawn behind them; its id.
pub fn add_group(c: &mut Canvas, ids: &[String], label: &str, seed: u64) -> Option<String> {
    let rects: Vec<_> = c
        .nodes
        .iter()
        .filter(|n| ids.contains(&n.id))
        .map(CanvasNode::rect)
        .collect();
    if rects.is_empty() {
        return None;
    }
    let x0 = rects.iter().map(|r| r.0).fold(f64::MAX, f64::min) - 40.0;
    let y0 = rects.iter().map(|r| r.1).fold(f64::MAX, f64::min) - 40.0;
    let x1 = rects.iter().map(|r| r.0 + r.2).fold(f64::MIN, f64::max) + 40.0;
    let y1 = rects.iter().map(|r| r.1 + r.3).fold(f64::MIN, f64::max) + 40.0;
    let id = new_id(c, seed);
    let mut g = blank(id.clone(), "group", x0, y0, x1 - x0, y1 - y0);
    g.label = Some(label.to_owned());
    // Groups go first: later nodes draw on top.
    c.nodes.insert(0, g);
    Some(id)
}

/// Replace a text card's Markdown, or a group's label.
pub fn set_text(c: &mut Canvas, id: &str, text: &str) -> bool {
    let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) else {
        return false;
    };
    let slot = match n.kind.as_str() {
        "text" => &mut n.text,
        "group" => &mut n.label,
        _ => return false,
    };
    if slot.as_deref() == Some(text) {
        return false;
    }
    *slot = Some(text.to_owned());
    true
}

/// One of JSON Canvas's six preset colours (`"1"`..`"6"`), a `#rrggbb`,
/// or none.
pub fn set_color(c: &mut Canvas, id: &str, color: Option<&str>) -> bool {
    let valid = color.is_none_or(|k| {
        matches!(k, "1" | "2" | "3" | "4" | "5" | "6")
            || (k.len() == 7 && k.starts_with('#') && k[1..].chars().all(|d| d.is_ascii_hexdigit()))
    });
    if !valid {
        return false;
    }
    let color = color.map(str::to_owned);
    if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
        if n.color == color {
            return false;
        }
        n.color = color;
        return true;
    }
    if let Some(e) = c.edges.iter_mut().find(|e| e.id == id) {
        if e.color == color {
            return false;
        }
        e.color = color;
        return true;
    }
    false
}

/// An edge from `from` to `to` with an arrow at `to`, unless one joins
/// them already or they are the same node; its id.
pub fn connect(c: &mut Canvas, from: &str, to: &str, seed: u64) -> Option<String> {
    if from == to || c.node(from).is_none() || c.node(to).is_none() {
        return None;
    }
    let joined = c.edges.iter().any(|e| {
        (e.from_node == from && e.to_node == to) || (e.from_node == to && e.to_node == from)
    });
    if joined {
        return None;
    }
    let id = new_id(c, seed);
    c.edges.push(CanvasEdge {
        id: id.clone(),
        from_node: from.to_owned(),
        to_node: to.to_owned(),
        from_side: None,
        to_side: None,
        from_end: None,
        to_end: Some("arrow".to_owned()),
        color: None,
        label: None,
        extra: Map::new(),
    });
    Some(id)
}

/// Set or clear an edge's label.
pub fn set_edge_label(c: &mut Canvas, id: &str, label: &str) -> bool {
    let Some(e) = c.edges.iter_mut().find(|e| e.id == id) else {
        return false;
    };
    let label = (!label.trim().is_empty()).then(|| label.trim().to_owned());
    if e.label == label {
        return false;
    }
    e.label = label;
    true
}

/// Remove a node (and the edges at it) or an edge.
pub fn remove(c: &mut Canvas, id: &str) -> bool {
    let before = (c.nodes.len(), c.edges.len());
    c.nodes.retain(|n| n.id != id);
    c.edges
        .retain(|e| e.id != id && e.from_node != id && e.to_node != id);
    before != (c.nodes.len(), c.edges.len())
}

/// Where an edge meets a node: the middle of side `side` of `rect`, or,
/// with no side given, of the side facing `toward`.
pub fn anchor(rect: (f64, f64, f64, f64), side: Option<&str>, toward: (f64, f64)) -> (f64, f64) {
    let (x, y, w, h) = rect;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let side = side.unwrap_or_else(|| {
        let (dx, dy) = (toward.0 - cx, toward.1 - cy);
        if dx.abs() * h > dy.abs() * w {
            if dx > 0.0 { "right" } else { "left" }
        } else if dy > 0.0 {
            "bottom"
        } else {
            "top"
        }
    });
    match side {
        "top" => (cx, y),
        "bottom" => (cx, y + h),
        "left" => (x, cy),
        _ => (x + w, cy),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: &str = r#"{
	"nodes": [
		{"id": "g", "type": "group", "x": 0, "y": 0, "width": 500, "height": 300, "label": "G"},
		{"id": "a", "type": "text", "x": 20, "y": 20, "width": 100, "height": 50, "text": "A", "monk-unknown": 1},
		{"id": "b", "type": "file", "x": 600, "y": 20, "width": 100, "height": 50, "file": "B.md"}
	],
	"edges": [{"id": "e", "fromNode": "a", "toNode": "b", "label": "to"}],
	"extra": true
}"#;

    fn board() -> Canvas {
        Canvas::parse(BOARD).unwrap()
    }

    #[test]
    fn moving_a_group_takes_its_nodes_and_numbers_stay_whole() {
        let mut c = board();
        assert!(move_node(&mut c, "g", 10.4, -5.0));
        assert_eq!(c.node("a").unwrap().rect(), (30.0, 15.0, 100.0, 50.0));
        assert_eq!(
            c.node("b").unwrap().rect(),
            (600.0, 20.0, 100.0, 50.0),
            "outside"
        );
        let json = c.to_json();
        assert!(json.contains("\"x\": 30,"), "{json}");
        assert!(!move_node(&mut c, "a", 0.2, 0.0), "under one unit");
        assert!(!move_node(&mut c, "nope", 5.0, 5.0));
    }

    #[test]
    fn resizing_has_a_floor() {
        let mut c = board();
        assert!(resize_node(&mut c, "a", 10.0, 500.0));
        assert_eq!(c.node("a").unwrap().rect(), (20.0, 20.0, MIN_WIDTH, 500.0));
        assert!(!resize_node(&mut c, "a", 10.0, 500.0));
    }

    #[test]
    fn adding_connecting_and_removing() {
        let mut c = board();
        let t = add_text(&mut c, 0.0, 0.0, "New", 1);
        let f = add_file(&mut c, 0.0, 0.0, "Notes/X.md", 1);
        assert_ne!(t, f, "ids are unique even from one seed");
        assert_eq!(t.len(), 16);
        assert!(connect(&mut c, &t, &f, 2).is_some());
        assert!(connect(&mut c, &f, &t, 3).is_none(), "already joined");
        assert!(connect(&mut c, &t, &t, 3).is_none());
        assert!(connect(&mut c, &t, "nope", 3).is_none());
        assert!(set_text(&mut c, &t, "Changed"));
        assert!(!set_text(&mut c, &f, "file cards have no text"));
        assert!(set_text(&mut c, "g", "Renamed group"));
        assert!(set_color(&mut c, &t, Some("3")));
        assert!(!set_color(&mut c, &t, Some("red")));
        assert!(set_color(&mut c, "e", Some("#a0b1c2")));
        assert!(set_edge_label(&mut c, "e", "  "));
        assert_eq!(c.edges[0].label, None);
        let edges = c.edges.len();
        assert!(remove(&mut c, &t));
        assert_eq!(c.edges.len(), edges - 1, "its edge went too");
        assert!(!remove(&mut c, &t));
        let g = add_group(&mut c, &["a".into(), "b".into()], "Both", 9).unwrap();
        assert_eq!(c.nodes[0].id, g, "drawn first");
        assert_eq!(c.nodes[0].rect(), (-20.0, -20.0, 760.0, 130.0));
        assert!(add_group(&mut c, &[], "None", 9).is_none());
    }

    #[test]
    fn unknown_keys_survive_an_edit() {
        let mut c = board();
        move_node(&mut c, "b", 1.0, 1.0);
        let json = c.to_json();
        assert!(json.contains("\"monk-unknown\": 1"));
        assert!(json.contains("\"extra\": true"));
        assert_eq!(Canvas::parse(&json).unwrap(), c);
    }

    #[test]
    fn anchors_face_the_other_node() {
        let r = (0.0, 0.0, 100.0, 50.0);
        assert_eq!(anchor(r, None, (500.0, 25.0)), (100.0, 25.0));
        assert_eq!(anchor(r, None, (-500.0, 25.0)), (0.0, 25.0));
        assert_eq!(anchor(r, None, (50.0, 400.0)), (50.0, 50.0));
        assert_eq!(anchor(r, Some("top"), (500.0, 25.0)), (50.0, 0.0));
    }
}
