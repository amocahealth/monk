//! Render a [`Subgraph`] for people to look at.
//!
//! - [`html`]: one self-contained, offline HTML file with two views: a
//!   radial **mind map** centered on a note, and a force-directed **graph**.
//!   It loads nothing from the network: vault contents are private.
//! - [`mermaid`]: a Mermaid `mindmap` block to paste into a note (Obsidian
//!   renders it). A mind map is a tree, so links that would close a cycle
//!   are left out of it.
//! - [`json`]: the subgraph as JSON, for other tools.
//! - [`canvas_html`]: a JSON Canvas board as one offline page.

pub mod chart;
pub mod layout;
mod tree;

use std::collections::{BTreeMap, HashMap};

use monk_graph::map::{MapNode, NodeKind, Subgraph};
use serde::Serialize;

pub use tree::{Tree, spanning_tree};

/// The page template; `/*__MONK_DATA__*/null` is replaced by the data.
const TEMPLATE: &str = include_str!("map.html");
const DATA_SLOT: &str = "/*__MONK_DATA__*/null";
const TITLE_SLOT: &str = "__MONK_TITLE__";

const CANVAS_TEMPLATE: &str = include_str!("canvas.html");

/// How much of a note a canvas card shows.
const EXCERPT_CHARS: usize = 600;

/// A canvas as one self-contained, offline page: its cards, groups and
/// edges where the canvas puts them, pan and zoom. File cards show the
/// note's title and the start of its text; nothing is loaded from disk or
/// the network, and all text goes in as text, never as HTML.
pub fn canvas_html(c: &monk_vault::canvas::CanvasIndex, notes: &[monk_core::Note]) -> String {
    use monk_vault::canvas::Points;
    let nodes: Vec<serde_json::Value> = c
        .canvas
        .nodes
        .iter()
        .map(|n| {
            let mut v = serde_json::to_value(n).expect("a canvas node serializes");
            let (x, y, w, h) = n.rect();
            v["x"] = x.into();
            v["y"] = y.into();
            v["width"] = w.max(1.0).into();
            v["height"] = h.max(1.0).into();
            if let Some((_, points)) = c.files.iter().find(|(id, _)| *id == n.id) {
                match points {
                    Points::Note(id) => {
                        if let Some(note) = notes.iter().find(|m| m.id.as_str() == id) {
                            v["title"] = note.title.clone().into();
                            v["excerpt"] = excerpt(&note.body).into();
                        }
                    }
                    Points::File(_) => {}
                    Points::Missing(_) => v["missing"] = true.into(),
                }
            }
            v
        })
        .collect();
    let data = serde_json::json!({
        "title": c.name,
        "nodes": nodes,
        "edges": c.canvas.edges,
    });
    CANVAS_TEMPLATE
        .replacen(TITLE_SLOT, &escape_html(&c.name), 1)
        .replacen(DATA_SLOT, &script_safe(&data.to_string()), 1)
}

/// The start of a note's text, without its title heading.
fn excerpt(body: &str) -> String {
    let text = body.trim_start();
    let text = match text.strip_prefix("# ") {
        Some(rest) => rest.split_once('\n').map_or("", |(_, r)| r),
        None => text,
    };
    let mut out: String = text.trim().chars().take(EXCERPT_CHARS).collect();
    if text.trim().chars().count() > EXCERPT_CHARS {
        out.push('…');
    }
    out
}

/// What [`html`] puts on the page besides the graph.
#[derive(Debug, Clone, Default)]
pub struct HtmlOptions {
    /// Page heading, e.g. the center note's title or the vault name.
    pub title: String,
    /// Absolute vault root, so the page can link notes to their files.
    /// `None` leaves file links out.
    pub vault_root: Option<String>,
    /// Relative URL of each node's page on a published site (`monk
    /// publish`), by node key; used when `vault_root` is `None`.
    pub pages: Option<BTreeMap<String, String>>,
}

#[derive(Serialize)]
struct PageData<'a> {
    title: &'a str,
    vault_root: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pages: Option<&'a BTreeMap<String, String>>,
    #[serde(flatten)]
    graph: &'a Subgraph,
}

/// The subgraph as pretty JSON.
pub fn json(g: &Subgraph) -> String {
    serde_json::to_string_pretty(g).expect("subgraph always serializes")
}

/// A complete, self-contained HTML page.
pub fn html(g: &Subgraph, opts: &HtmlOptions) -> String {
    let data = serde_json::to_string(&PageData {
        title: &opts.title,
        vault_root: opts.vault_root.as_deref(),
        pages: opts.pages.as_ref(),
        graph: g,
    })
    .expect("page data always serializes");
    TEMPLATE
        .replacen(TITLE_SLOT, &escape_html(&opts.title), 1)
        .replacen(DATA_SLOT, &script_safe(&data), 1)
}

/// A Mermaid `mindmap` of the subgraph's spanning tree.
///
/// Rooted at the center note; for a whole-vault map, at a node titled
/// `title` whose children are the most connected notes.
pub fn mermaid(g: &Subgraph, title: &str) -> String {
    let tree = spanning_tree(g);
    let by_key: HashMap<&str, &MapNode> = g.nodes.iter().map(|n| (n.key.as_str(), n)).collect();
    let mut out = String::from("mindmap\n");
    let mut ids = 0usize;

    let root_label = match tree.root {
        Some(k) => by_key.get(k).map_or(k, |n| n.label.as_str()),
        None => title,
    };
    out.push_str(&format!("  root(({}))\n", mermaid_text(root_label)));
    let mut stack: Vec<(&str, usize)> = tree
        .children_of(tree.root)
        .iter()
        .rev()
        .map(|k| (*k, 2))
        .collect();
    while let Some((key, depth)) = stack.pop() {
        ids += 1;
        let indent = "  ".repeat(depth);
        let line = match by_key.get(key) {
            Some(n) => {
                let text = mermaid_text(&n.label);
                match n.kind {
                    NodeKind::Note => format!("n{ids}[{text}]"),
                    // A cloud: a note that is linked to but not written yet.
                    NodeKind::Missing => format!("n{ids})? {text}("),
                    NodeKind::Tag => format!(
                        "n{ids}{{{{{}}}}}",
                        mermaid_text(n.label.trim_start_matches('#'))
                    ),
                }
            }
            None => format!("n{ids}[{}]", mermaid_text(key)),
        };
        out.push_str(&format!("{indent}{line}\n"));
        for child in tree.children_of(Some(key)).iter().rev() {
            stack.push((child, depth + 1));
        }
    }
    out
}

/// Mermaid mindmap text cannot hold its shape delimiters or quotes, and
/// `#`/`;` start entity codes: keep words, drop the rest.
fn mermaid_text(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '(' | ')' | '[' | ']' | '{' | '}' | '"' | '`' | '#' | ';' | '<' | '>' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.is_empty() {
        "untitled".into()
    } else {
        words.join(" ")
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// JSON placed inside a `<script>` must not contain `</script>` or HTML
/// comment openers. `<`, `>` and `&` only occur inside JSON strings, where
/// their `\u` escapes mean the same thing. U+2028/2029 break old JS parsers.
fn script_safe(json: &str) -> String {
    json.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

#[cfg(test)]
mod tests {
    use monk_graph::map::MapEdge;

    use super::*;

    fn node(key: &str, label: &str, kind: NodeKind) -> MapNode {
        MapNode {
            key: key.into(),
            label: label.into(),
            kind,
            path: None,
            tags: vec![],
            depth: None,
        }
    }

    fn edge(from: &str, to: &str) -> MapEdge {
        MapEdge {
            from: from.into(),
            to: to.into(),
            kind: "link".into(),
        }
    }

    fn sample() -> Subgraph {
        Subgraph {
            center: Some("Hub".into()),
            nodes: vec![
                node("Hub", "Hub (main)", NodeKind::Note),
                node("A", "Alpha [draft]", NodeKind::Note),
                node("B", "B", NodeKind::Note),
                node("?Ghost", "Ghost", NodeKind::Missing),
                node("#idea", "#idea", NodeKind::Tag),
            ],
            edges: vec![
                edge("Hub", "A"),
                edge("B", "Hub"),
                edge("A", "B"), // closes a cycle: not in the tree
                edge("A", "?Ghost"),
                edge("B", "#idea"),
            ],
            truncated: false,
        }
    }

    #[test]
    fn templates_name_their_generator() {
        let tag = format!(
            "<meta name=\"generator\" content=\"{}\">",
            monk_core::brand::BYLINE
        );
        assert!(TEMPLATE.contains(&tag));
        assert!(CANVAS_TEMPLATE.contains(&tag));
    }

    #[test]
    fn mermaid_is_a_tree_with_safe_text() {
        assert_eq!(
            mermaid(&sample(), "Vault"),
            "mindmap\n  root((Hub main))\n    n1[Alpha draft]\n      n2)? Ghost(\n    n3[B]\n      n4{{idea}}\n"
        );
    }

    #[test]
    fn html_embeds_data_safely() {
        let mut g = sample();
        g.nodes[1].label = "</script><script>alert(1)</script>".into();
        let page = html(
            &g,
            &HtmlOptions {
                title: "A <b>map</b>".into(),
                ..HtmlOptions::default()
            },
        );
        assert!(!page.contains(DATA_SLOT), "data slot filled");
        assert!(page.contains("<title>A &lt;b&gt;map&lt;/b&gt; · Monk</title>"));
        assert!(
            !page.contains("</script><script>alert"),
            "label cannot close the script"
        );
        assert!(page.contains(r"</script>"));
        assert!(
            !page.contains("https://"),
            "the page must load nothing remote"
        );
    }

    #[test]
    fn json_round_trips() {
        let v: serde_json::Value = serde_json::from_str(&json(&sample())).unwrap();
        assert_eq!(v["center"], "Hub");
        assert_eq!(v["nodes"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn canvas_page_is_offline_and_text_only() {
        let canvas = monk_vault::canvas::Canvas::parse(
            r#"{"nodes":[{"id":"t","type":"text","text":"<script>alert(1)</script> [[A]]","x":0,"y":0,"width":200,"height":100},
                        {"id":"f","type":"file","file":"A.md","x":300,"y":0,"width":200,"height":100},
                        {"id":"u","type":"link","url":"https://example.org","x":0,"y":200,"width":200,"height":100}],
               "edges":[{"id":"e","fromNode":"t","toNode":"f","label":"</script>"}]}"#,
        )
        .unwrap();
        let note = monk_vault::parse_note(std::path::Path::new("A.md"), "# A\nHello <b>there</b>");
        let files = monk_vault::FileIndex::new(std::iter::empty());
        let ix = monk_vault::canvas::index(
            "B<oard>.canvas",
            canvas,
            std::slice::from_ref(&note),
            &files,
        );
        let page = canvas_html(&ix, &[note]);
        assert!(page.contains("default-src 'none'"));
        assert!(
            !page.contains("<script>alert"),
            "card text is data, not markup"
        );
        assert!(
            !page.contains("</script>\""),
            "no early end of the data block"
        );
        assert!(page.contains("B&lt;oard&gt; · Monk"));
        assert!(page.contains("Hello \\u003cb\\u003ethere"));
        // The only remote address is the link card's own text, as data.
        assert_eq!(page.matches("https://").count(), 1);
        assert!(!CANVAS_TEMPLATE.contains("https://"));
        assert!(!CANVAS_TEMPLATE.contains("innerHTML"));
    }
}
