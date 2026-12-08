//! Render a [`Subgraph`] for people to look at.
//!
//! - [`html`]: one self-contained, offline HTML file with two views: a
//!   radial **mind map** centered on a note, and a force-directed **graph**.
//!   It loads nothing from the network: vault contents are private.
//! - [`mermaid`]: a Mermaid `mindmap` block to paste into a note (Obsidian
//!   renders it). A mind map is a tree, so links that would close a cycle
//!   are left out of it.
//! - [`json`]: the subgraph as JSON, for other tools.

mod tree;

use std::collections::{BTreeMap, HashMap};

use monk_graph::map::{MapNode, NodeKind, Subgraph};
use serde::Serialize;

pub use tree::{Tree, spanning_tree};

/// The page template; `/*__MONK_DATA__*/null` is replaced by the data.
const TEMPLATE: &str = include_str!("map.html");
const DATA_SLOT: &str = "/*__MONK_DATA__*/null";
const TITLE_SLOT: &str = "__MONK_TITLE__";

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
}
