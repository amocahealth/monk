//! Extract the subgraph shown by mind-map and graph views.
//!
//! Node keys are unique across kinds: a note's key is its id, a missing
//! target's is `?name`, a tag's is `#name`.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use serde_json::Value;

use crate::{GraphError, Relate, Row, params};

/// What a map node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    /// A note in the vault.
    Note,
    /// A link target with no note.
    Missing,
    /// A tag (only when [`MapOptions::tags`] is set).
    Tag,
}

/// A node of a map.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MapNode {
    /// Unique across kinds: a note id, `?name` or `#name`.
    pub key: String,
    /// Text to show: a note's title, a missing note's name, `#tag`.
    pub label: String,
    /// Note, missing note or tag.
    pub kind: NodeKind,
    /// Vault-relative file path (notes only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The note's tags (empty for other kinds).
    pub tags: Vec<String>,
    /// Hops from the center (0 = center); `None` in whole-vault maps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
}

/// An edge of a map, between node keys.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct MapEdge {
    /// Key of the linking note.
    pub from: String,
    /// Key of the target note, missing note or tag.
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
    /// Edges between nodes of the map.
    pub edges: Vec<MapEdge>,
    /// True if `limit` cut nodes off.
    pub truncated: bool,
}

/// How much of the graph a map takes.
#[derive(Debug, Clone)]
pub struct MapOptions {
    /// Hops from the center (ignored for whole-vault maps).
    pub depth: u32,
    /// Maximum number of note and missing nodes (tags come on top).
    pub limit: usize,
    /// Add a node per tag, linked to its notes.
    pub tags: bool,
    /// Only these notes (ids) appear, besides the center; missing notes
    /// appear when a note in scope links to them. `None`: every note.
    /// Build it with [`scope`].
    pub scope: Option<HashSet<String>>,
}

impl Default for MapOptions {
    fn default() -> Self {
        MapOptions {
            depth: 2,
            limit: 300,
            tags: false,
            scope: None,
        }
    }
}

/// Which notes a map may show. Each field that is set must match (AND);
/// the values inside one field are alternatives (OR).
#[derive(Debug, Clone, Default)]
pub struct MapFilter {
    /// Tags, without `#`; a tag also matches its nested tags (`a` matches `a/b`).
    pub tags: Vec<String>,
    /// Vault-relative folders; a note matches if it is anywhere below one.
    pub folders: Vec<String>,
    /// A read-only Cypher statement returning note ids in an `id` column.
    pub query: Option<String>,
}

impl MapFilter {
    /// Whether no field is set, so every note passes.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.folders.is_empty() && self.query.is_none()
    }
}

/// The ids of the notes that pass `filter`, for [`MapOptions::scope`];
/// `None` if the filter is empty. Run it on a read-only handle: the
/// filter's query is user-written.
pub fn scope(relate: &Relate, filter: &MapFilter) -> Result<Option<HashSet<String>>, GraphError> {
    if filter.is_empty() {
        return Ok(None);
    }
    let mut sets: Vec<HashSet<String>> = Vec::new();
    if !filter.tags.is_empty() {
        let tags: Vec<String> = filter
            .tags
            .iter()
            .map(|t| t.trim().trim_start_matches('#').to_lowercase())
            .collect();
        let rows = relate.query(
            "MATCH (n:Note)
             WHERE any(x IN n.tags WHERE x IN $tags OR any(t IN $tags WHERE x STARTS WITH t + '/'))
             RETURN n.id AS id",
            &params! { "tags" => tags },
        )?;
        sets.push(ids_of(&rows));
    }
    if !filter.folders.is_empty() {
        let folders: Vec<String> = filter
            .folders
            .iter()
            .map(|f| {
                let f = f.trim().replace('\\', "/");
                let f = f.trim_matches('/');
                // The vault root (`/` or `.`) holds every note.
                if f.is_empty() || f == "." {
                    String::new()
                } else {
                    format!("{f}/")
                }
            })
            .collect();
        let rows = relate.query(
            "MATCH (n:Note) WHERE any(f IN $folders WHERE n.path STARTS WITH f) RETURN n.id AS id",
            &params! { "folders" => folders },
        )?;
        sets.push(ids_of(&rows));
    }
    if let Some(query) = &filter.query {
        let rows = relate.query(query, &params! {})?;
        if rows.iter().any(|r| !r.contains_key("id")) {
            return Err(GraphError::Query {
                code: "validation_error".into(),
                message: "a map query must return note ids in a column named `id`".into(),
                retryable: false,
            });
        }
        sets.push(ids_of(&rows));
    }
    let mut sets = sets.into_iter();
    let first = sets.next().unwrap_or_default();
    Ok(Some(sets.fold(first, |acc, s| {
        acc.intersection(&s).cloned().collect()
    })))
}

fn ids_of(rows: &[Row]) -> HashSet<String> {
    rows.iter().filter_map(|r| str_of(r, "id")).collect()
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
                "UNWIND $frontier AS k MATCH (:Note {id: k})-[:LINKS_TO]-(b) WHERE b:Note OR b:Missing RETURN DISTINCT ",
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
            if seen.contains(&node.key) || !in_scope(&opts, &node) {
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

fn in_scope(opts: &MapOptions, node: &MapNode) -> bool {
    match (&opts.scope, node.kind) {
        (Some(scope), NodeKind::Note) => scope.contains(&node.key),
        _ => true,
    }
}

/// The best-connected notes of the whole vault (and the missing notes they
/// point to), up to `opts.limit`, with every link among them.
pub fn whole_vault(relate: &Relate, opts: MapOptions) -> Result<Subgraph, GraphError> {
    let rows = match &opts.scope {
        None => relate.query(
            concat!(
                "MATCH (b) WHERE b:Note OR b:Missing RETURN ",
                node_fields!(),
                ", COUNT { (b)-[:LINKS_TO]-() } AS degree ORDER BY degree DESC, key LIMIT $limit"
            ),
            &params! { "limit" => opts.limit + 1 },
        )?,
        Some(scope) => {
            let mut ids: Vec<&String> = scope.iter().collect();
            ids.sort();
            relate.query(
                concat!(
                    "MATCH (b) WHERE (b:Note AND b.id IN $ids) OR (b:Missing AND EXISTS {
                       MATCH (a:Note)-[:LINKS_TO]->(b) WHERE a.id IN $ids }) RETURN ",
                    node_fields!(),
                    ", COUNT { (b)-[:LINKS_TO]-() } AS degree ORDER BY degree DESC, key LIMIT $limit"
                ),
                &params! { "ids" => ids, "limit" => opts.limit + 1 },
            )?
        }
    };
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
         MATCH (a:Note {id: id})-[r:LINKS_TO]->(b) WHERE b:Note OR b:Missing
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
