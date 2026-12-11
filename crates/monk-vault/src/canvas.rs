//! JSON Canvas (`.canvas`, jsoncanvas.org 1.0): Obsidian's boards of text
//! cards, files, links and groups joined by edges.
//!
//! Keys Monk does not know are kept, so a canvas read and written back
//! stays byte-for-byte what other apps expect of it.

use std::path::Path;

use monk_core::{Note, NoteId};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

use crate::{FileIndex, Resolver, Target};

/// A parsed `.canvas` file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    /// Nodes in file order, which is their z-order (first is at the back).
    #[serde(default)]
    pub nodes: Vec<CanvasNode>,
    /// Edges between nodes.
    #[serde(default)]
    pub edges: Vec<CanvasEdge>,
    /// Top-level keys Monk does not know, kept for the round trip.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A node on a canvas: a text card, file, link or group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasNode {
    /// Unique id within the canvas.
    pub id: String,
    /// `text`, `file`, `link` or `group`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Left edge, in canvas pixels.
    #[serde(default = "zero")]
    pub x: Number,
    /// Top edge, in canvas pixels.
    #[serde(default = "zero")]
    pub y: Number,
    /// Width, in canvas pixels.
    #[serde(default = "zero")]
    pub width: Number,
    /// Height, in canvas pixels.
    #[serde(default = "zero")]
    pub height: Number,
    /// A preset (`1` to `6`) or a hex color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// A text card's Markdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A file node's vault path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// A file node's `#heading` or `#^block`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subpath: Option<String>,
    /// A link node's URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// A group's label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Keys Monk does not know, kept for the round trip.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A line between two nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasEdge {
    /// Unique id within the canvas.
    pub id: String,
    /// Id of the node it starts at.
    pub from_node: String,
    /// Id of the node it ends at.
    pub to_node: String,
    /// Side it leaves from: `top`, `right`, `bottom` or `left`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    /// Side it arrives at: `top`, `right`, `bottom` or `left`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_side: Option<String>,
    /// Shape at the start: `none` or `arrow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_end: Option<String>,
    /// Shape at the end: `none` or `arrow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_end: Option<String>,
    /// A preset (`1` to `6`) or a hex color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Text shown on the line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Keys Monk does not know, kept for the round trip.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn zero() -> Number {
    Number::from(0)
}

impl CanvasNode {
    /// Position and size as numbers: `(x, y, width, height)`. Kept as
    /// written in the file (`120`, not `120.0`) for the round trip.
    pub fn rect(&self) -> (f64, f64, f64, f64) {
        let f = |n: &Number| n.as_f64().unwrap_or(0.0);
        (f(&self.x), f(&self.y), f(&self.width), f(&self.height))
    }
}

impl Canvas {
    /// Parse a canvas file; empty text is an empty canvas.
    pub fn parse(text: &str) -> Result<Canvas, serde_json::Error> {
        if text.trim().is_empty() {
            return Ok(Canvas::default());
        }
        serde_json::from_str(text)
    }

    /// As Obsidian writes it: tab-indented JSON.
    pub fn to_json(&self) -> String {
        let mut out = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b"\t");
        let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
        self.serialize(&mut ser)
            .expect("a canvas always serializes");
        String::from_utf8(out).expect("serde_json writes UTF-8")
    }

    /// The node with id `id`.
    pub fn node(&self, id: &str) -> Option<&CanvasNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

/// What a canvas node points at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "key", rename_all = "snake_case")]
pub enum Points {
    /// A note, by id.
    Note(String),
    /// A file that is not a note, by vault path.
    File(String),
    /// Nothing in the vault: a missing note's id, or the path as written.
    Missing(String),
}

/// A canvas as the graph stores it: what is on it and how its file nodes
/// connect.
#[derive(Debug, Clone, Serialize)]
pub struct CanvasIndex {
    /// Vault path of the `.canvas` file.
    pub path: String,
    /// File name without `.canvas`.
    pub name: String,
    /// The parsed canvas.
    pub canvas: Canvas,
    /// `(node id, what it shows)` for file nodes.
    pub files: Vec<(String, Points)>,
    /// `(card id, what a [[link]] in it reaches)` for text cards.
    pub links: Vec<(String, Points)>,
    /// Edges whose two ends are file nodes: `(edge id, from, to, label)`.
    pub edges: Vec<(String, String, String, Option<String>)>,
}

/// Parse and resolve the canvas at `path` against the vault's notes and
/// files.
pub fn index(path: &str, canvas: Canvas, notes: &[Note], files: &FileIndex) -> CanvasIndex {
    let resolver = Resolver::new(notes);
    let ids: std::collections::HashSet<&str> = notes.iter().map(|n| n.id.as_str()).collect();
    let point = |file: &str| -> Points {
        let file = file.trim_start_matches('/');
        if file.to_ascii_lowercase().ends_with(".md") {
            let id = NoteId::from_rel_path(Path::new(file));
            // A missing note goes by its id, as a `[[link]]` to it would.
            return if ids.contains(id.as_str()) {
                Points::Note(id.as_str().to_owned())
            } else {
                Points::Missing(id.as_str().to_owned())
            };
        }
        match files.resolve(file) {
            Some(f) => Points::File(f.to_owned()),
            None => Points::Missing(file.to_owned()),
        }
    };
    let mut out_files = Vec::new();
    let mut links = Vec::new();
    for n in &canvas.nodes {
        match (n.kind.as_str(), &n.file, &n.text) {
            ("file", Some(f), _) => out_files.push((n.id.clone(), point(f))),
            ("text", _, Some(t)) => {
                let card = crate::parse_note(Path::new("card.md"), t);
                for l in &card.links {
                    let to = match resolver.resolve(&l.target) {
                        Target::Note(id) => Points::Note(id.as_str().to_owned()),
                        Target::Missing(name) => match files.resolve(&l.target) {
                            Some(f) => Points::File(f.to_owned()),
                            None => Points::Missing(name),
                        },
                    };
                    if !links.contains(&(n.id.clone(), to.clone())) {
                        links.push((n.id.clone(), to));
                    }
                }
            }
            _ => {}
        }
    }
    let is_file = |id: &str| out_files.iter().any(|(n, _)| n == id);
    let edges = canvas
        .edges
        .iter()
        .filter(|e| is_file(&e.from_node) && is_file(&e.to_node))
        .map(|e| {
            (
                e.id.clone(),
                e.from_node.clone(),
                e.to_node.clone(),
                e.label.clone(),
            )
        })
        .collect();
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_end_matches(".canvas")
        .to_owned();
    CanvasIndex {
        path: path.to_owned(),
        name,
        canvas,
        files: out_files,
        links,
        edges,
    }
}

/// Every `.canvas` among `files` (a scan's), read, parsed and resolved.
/// A canvas that cannot be read or parsed is left out, with the reason.
pub fn load_all(
    vault: &crate::Vault,
    files: &[String],
    notes: &[Note],
) -> (Vec<CanvasIndex>, Vec<(String, String)>) {
    let index_of = FileIndex::new(files.iter().cloned());
    let mut out = Vec::new();
    let mut bad = Vec::new();
    for path in files
        .iter()
        .filter(|f| f.to_ascii_lowercase().ends_with(".canvas"))
    {
        match std::fs::read_to_string(vault.root().join(path)) {
            Ok(text) => match Canvas::parse(&text) {
                Ok(c) => out.push(index(path, c, notes, &index_of)),
                Err(e) => bad.push((path.clone(), e.to_string())),
            },
            Err(e) => bad.push((path.clone(), e.to_string())),
        }
    }
    (out, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"{
	"nodes":[
		{"id":"a","type":"text","x":0,"y":0,"width":200,"height":80,"text":"See [[Dune]] and [[Nowhere]]","styleAttributes":{"shape":"pill"}},
		{"id":"b","type":"file","x":300,"y":0,"width":200,"height":80,"file":"Books/Dune.md","subpath":"#Plot"},
		{"id":"c","type":"file","x":300,"y":200,"width":200,"height":80,"file":"img/cover.png"},
		{"id":"d","type":"file","x":0,"y":200,"width":200,"height":80,"file":"Gone.md"},
		{"id":"g","type":"group","x":-20,"y":-20,"width":600,"height":400,"label":"Books","background":"bg.png"},
		{"id":"u","type":"link","x":0,"y":400,"width":200,"height":80,"url":"https://example.org"}
	],
	"edges":[
		{"id":"e1","fromNode":"b","fromSide":"bottom","toNode":"c","toSide":"top","label":"cover","toEnd":"arrow"},
		{"id":"e2","fromNode":"a","toNode":"b"},
		{"id":"e3","fromNode":"d","toNode":"b","custom":1}
	],
	"metadata":{"version":"1.0-1.0"}
}"##;

    #[test]
    fn round_trip_keeps_unknown_keys() {
        let c = Canvas::parse(SAMPLE).unwrap();
        assert_eq!(c.nodes.len(), 6);
        assert_eq!(c.nodes[0].extra["styleAttributes"]["shape"], "pill");
        assert_eq!(c.edges[2].extra["custom"], 1);
        let again = Canvas::parse(&c.to_json()).unwrap();
        assert_eq!(again, c);
        let a: Value = serde_json::from_str(SAMPLE).unwrap();
        let b: Value = serde_json::from_str(&c.to_json()).unwrap();
        assert_eq!(a, b, "nothing added, nothing lost");
        assert_eq!(Canvas::parse("").unwrap(), Canvas::default());
    }

    #[test]
    fn indexes_what_a_canvas_shows() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Books")).unwrap();
        std::fs::create_dir_all(dir.path().join("img")).unwrap();
        std::fs::write(dir.path().join("Books/Dune.md"), "# Dune").unwrap();
        std::fs::write(dir.path().join("img/cover.png"), "x").unwrap();
        let scan = crate::Vault::open(dir.path()).unwrap().scan().unwrap();
        let files = FileIndex::new(scan.files.iter().cloned());
        let ix = index(
            "Boards/Reading.canvas",
            Canvas::parse(SAMPLE).unwrap(),
            &scan.notes,
            &files,
        );
        assert_eq!(ix.name, "Reading");
        assert_eq!(
            ix.files,
            [
                ("b".to_owned(), Points::Note("Books/Dune".into())),
                ("c".to_owned(), Points::File("img/cover.png".into())),
                ("d".to_owned(), Points::Missing("Gone".into())),
            ]
        );
        assert_eq!(
            ix.links,
            [
                ("a".to_owned(), Points::Note("Books/Dune".into())),
                ("a".to_owned(), Points::Missing("Nowhere".into())),
            ]
        );
        let edges: Vec<&str> = ix.edges.iter().map(|e| e.0.as_str()).collect();
        assert_eq!(edges, ["e1", "e3"]);
    }
}
