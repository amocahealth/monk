//! Extract the subgraph shown by mind-map and graph views.
//!
//! Node keys are unique across kinds: a note's key is its id, a missing
//! target's is `?name`, a tag's is `#name`.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use serde_json::Value;

use crate::{GraphError, Relate, Row, params};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Note,
    Missing,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MapNode {
    pub key: String,
    pub label: String,
    pub kind: NodeKind,
    /// Vault-relative file path (notes only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub tags: Vec<String>,
    /// Hops from the center (0 = center); `None` in whole-vault maps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct MapEdge {
    pub from: String,
    pub to: String,
    /// `link`, `embed` or `tag`.
    pub kind: String,
}

/// A bounded piece of the graph, ready to render.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Subgraph {
    /// Key of the center note, if the map is centered.
    pub center: Option<String>,
    /// Nodes in discovery order (center first, then by depth).
    pub nodes: Vec<MapNode>,
    pub edges: Vec<MapEdge>,
    /// True if `limit` cut nodes off.
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct MapOptions {
    /// Hops from the center (ignored for whole-vault maps).
    pub depth: u32,
    /// Maximum number of note and missing nodes (tags come on top).
    pub limit: usize,
    /// Add a node per tag, linked to its notes.
    pub tags: bool,
}

impl Default for MapOptions {
    fn default() -> Self {
        MapOptions {
            depth: 2,
            limit: 300,
            tags: false,
        }
    }
}

/// The RETURN columns describing node `b`, shared by the queries below.
/// A macro so the statements stay literals (`concat!`), never `format!`.
macro_rules! node_fields {
    () => {
        "CASE WHEN b:Note THEN b.id ELSE '?' + b.name END AS key,
         coalesce(b.title, b.name) AS label, b:Note AS is_note, b.tags AS tags, b.path AS path"
    };
}

/// Everything within `opts.depth` links (either direction) of note `center`.
/// Breadth-first, so when `opts.limit` cuts, the closest notes stay.
/// Returns `None` if there is no note with that id.
pub fn neighborhood(
    relate: &Relate,
    center: &str,
    opts: MapOptions,
) -> Result<Option<Subgraph>, GraphError> {
    let rows = relate.query(
        concat!("MATCH (b:Note {id: $id}) RETURN ", node_fields!()),
        &params! { "id" => center },
    )?;
    let Some(root) = rows.first().and_then(|r| node_from_row(r, Some(0))) else {
        return Ok(None);
    };

    let mut g = Subgraph {
        center: Some(root.key.clone()),
        ..Subgraph::default()
    };
    let mut seen: HashSet<String> = HashSet::from([root.key.clone()]);
    let mut frontier = vec![root.key.clone()];
    g.nodes.push(root);

    for depth in 1..=opts.depth {
        if frontier.is_empty() {
            break;
        }
        let rows = relate.query(
            concat!(
                "UNWIND $frontier AS k MATCH (:Note {id: k})-[:LINKS_TO]-(b) RETURN DISTINCT ",
                node_fields!(),
                " ORDER BY key"
            ),
            &params! { "frontier" => frontier },
        )?;
        let mut next = Vec::new();
        for row in &rows {
            let Some(node) = node_from_row(row, Some(depth)) else {
                continue;
            };
            if seen.contains(&node.key) {
                continue;
            }
            if seen.len() >= opts.limit {
                g.truncated = true;
                continue;
            }
            seen.insert(node.key.clone());
            if node.kind == NodeKind::Note {
                next.push(node.key.clone());
            }
            g.nodes.push(node);
        }
        frontier = next;
    }

    // Every link among the collected nodes, including those between two
    // notes at the outermost depth that the walk never crossed.
    let mut edges = HashSet::new();
    add_edges_among(relate, &g.nodes, &mut edges)?;
    Ok(Some(finish(g, edges, opts.tags)))
}

/// The best-connected notes of the whole vault (and the missing notes they
/// point to), up to `opts.limit`, with every link among them.
pub fn whole_vault(relate: &Relate, opts: MapOptions) -> Result<Subgraph, GraphError> {
    let rows = relate.query(
        concat!(
            "MATCH (b) WHERE b:Note OR b:Missing RETURN ",
            node_fields!(),
            ", COUNT { (b)-[:LINKS_TO]-() } AS degree ORDER BY degree DESC, key LIMIT $limit"
        ),
        &params! { "limit" => opts.limit + 1 },
    )?;
    let mut g = Subgraph {
        truncated: rows.len() > opts.limit,
        ..Subgraph::default()
    };
    g.nodes = rows
        .iter()
        .take(opts.limit)
        .filter_map(|r| node_from_row(r, None))
        .collect();
    let mut edges = HashSet::new();
    add_edges_among(relate, &g.nodes, &mut edges)?;
    Ok(finish(g, edges, opts.tags))
}

fn add_edges_among(
    relate: &Relate,
    nodes: &[MapNode],
    edges: &mut HashSet<MapEdge>,
) -> Result<(), GraphError> {
    let keys: HashSet<&str> = nodes.iter().map(|n| n.key.as_str()).collect();
    let ids: Vec<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Note)
        .map(|n| n.key.as_str())
        .collect();
    let rows = relate.query(
        "UNWIND $ids AS id
         MATCH (a:Note {id: id})-[r:LINKS_TO]->(b)
         RETURN a.id AS from_key, r.kind AS kind,
                CASE WHEN b:Note THEN b.id ELSE '?' + b.name END AS key",
        &params! { "ids" => ids },
    )?;
    for row in &rows {
        if let (Some(from), Some(to)) = (str_of(row, "from_key"), str_of(row, "key"))
            && keys.contains(to.as_str())
        {
            let kind = str_of(row, "kind").unwrap_or_else(|| "link".into());
            edges.insert(MapEdge { from, to, kind });
        }
    }
    Ok(())
}

fn finish(mut g: Subgraph, edges: HashSet<MapEdge>, with_tags: bool) -> Subgraph {
    let mut edges: Vec<MapEdge> = edges.into_iter().collect();
    // A link and an embed between the same pair are both kept; exact
    // duplicates (the same link in body and frontmatter) are not.
    edges.sort();
    if with_tags {
        let mut tags: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for n in g.nodes.iter().filter(|n| n.kind == NodeKind::Note) {
            for t in &n.tags {
                tags.entry(t.clone()).or_default().push(n.key.clone());
            }
        }
        for (tag, notes) in tags {
            let key = format!("#{tag}");
            for note in notes {
                edges.push(MapEdge {
                    from: note,
                    to: key.clone(),
                    kind: "tag".into(),
                });
            }
            g.nodes.push(MapNode {
                key,
                label: format!("#{tag}"),
                kind: NodeKind::Tag,
                path: None,
                tags: Vec::new(),
                depth: None,
            });
        }
    }
    g.edges = edges;
    g
}

fn node_from_row(row: &Row, depth: Option<u32>) -> Option<MapNode> {
    let is_note = row.get("is_note").and_then(Value::as_bool)?;
    Some(MapNode {
        key: str_of(row, "key")?,
        label: str_of(row, "label")?,
        kind: if is_note {
            NodeKind::Note
        } else {
            NodeKind::Missing
        },
        path: str_of(row, "path"),
        tags: row
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        depth,
    })
}

fn str_of(row: &Row, k: &str) -> Option<String> {
    row.get(k).and_then(Value::as_str).map(str::to_owned)
}

/// Degree of every node within the subgraph, for sizing nodes.
pub fn degrees(g: &Subgraph) -> HashMap<&str, usize> {
    let mut d: HashMap<&str, usize> = g.nodes.iter().map(|n| (n.key.as_str(), 0)).collect();
    for e in &g.edges {
        for k in [e.from.as_str(), e.to.as_str()] {
            if let Some(c) = d.get_mut(k) {
                *c += 1;
            }
        }
    }
    d
}
