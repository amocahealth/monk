//! Project a scanned vault into the harness graph.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use monk_core::{LinkKind, Note};
use monk_vault::Relation;
use monk_vault::canvas::{CanvasIndex, Points};
use monk_vault::{Resolver, Target, link_key, name_keys};
use serde_json::{Value, json};

use crate::{GraphError, Relate, params, schema};

/// What a sync changed in the graph.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// Notes new to the graph.
    pub added: usize,
    /// Notes written again: their file changed, or the graph was rebuilt.
    pub updated: usize,
    /// Notes left as they were.
    pub unchanged: usize,
    /// Notes deleted from the graph: their file is gone.
    pub removed: usize,
    /// `(old id, new id)` for notes whose file moved or was renamed. They
    /// are not counted in `added` or `removed`.
    pub renamed: Vec<(String, String)>,
    /// New ids of the renames in `renamed` whose content also changed
    /// (matched by similarity, not by hash).
    pub edited_renames: Vec<String>,
    /// Links in the vault that reach a note or an attachment.
    pub links: usize,
    /// Links in the vault that reach nothing.
    pub missing_links: usize,
    /// Tags on notes, counted once per note.
    pub tags: usize,
    /// The graph was written by another version of Monk's indexing (or is
    /// new), so every note and edge was rewritten.
    pub rebuilt: bool,
}

/// The version of what a sync writes. Bump it whenever parsing, link
/// resolution or the projection changes, so that a graph written before is
/// rewritten in full on its next sync, including notes whose files did not
/// change. Stored on `(:Meta {key: 'index'})`.
pub const INDEX_VERSION: i64 = 7;

/// Stands in the statement list for [`TYPED_EDGES`].
const TYPED_EDGES_MARK: &str = "-- typed edges --";

/// One statement per typed relationship (ADR 0030): `(a)-[:SUPPORTS]->(b)`
/// beside `LINKS_TO` for each link through a property whose type declares
/// that relation, and `CITES` for each `[@citekey]`. The relationship type
/// comes from the fixed list [`Relation::ALL`]; the values stay `$params`.
static TYPED_EDGES: LazyLock<Vec<String>> = LazyLock::new(|| {
    Relation::ALL
        .iter()
        .map(|r| {
            format!(
                "UNWIND $typed AS l WITH l WHERE l.rel = '{r}'
                 MATCH (a:Note {{id: l.from}}) MATCH (b:Note {{id: l.to}})
                 CREATE (a)-[:{r} {{via: l.via, locator: l.locator}}]->(b)",
                r = r.as_str()
            )
        })
        .collect()
});

/// Every edge a note's own text makes, deleted before it is rewritten.
static DELETE_EDGES: LazyLock<String> = LazyLock::new(|| {
    let typed: Vec<&str> = Relation::ALL.iter().map(|r| r.as_str()).collect();
    format!(
        "MATCH (a:Note)-[e:LINKS_TO|TAGGED|OF_TYPE|ON_DAY|{}]->() WHERE a.id IN $dirty DELETE e",
        typed.join("|")
    )
});

/// The typed relationship a resolved link makes: `CITES` for a citation,
/// else the relation its property declares.
fn relation_of(from: Option<&Note>, link: &monk_core::Link) -> Option<&'static str> {
    if link.kind == LinkKind::Cite {
        return Some(Relation::Cites.as_str());
    }
    let via = link.via.as_deref()?;
    let rel = from?
        .props
        .iter()
        .find(|p| p.key.eq_ignore_ascii_case(via))?
        .relation
        .as_deref()?;
    Relation::ALL.iter().map(|r| r.as_str()).find(|r| *r == rel)
}

/// What the graph already holds about a note.
struct Known {
    hash: String,
    /// [`props_hash`] when the node was written: types can change while
    /// the file does not (`.obsidian/types.json`, `.monk/types/`).
    props_hash: String,
    former_ids: Vec<String>,
    aliases: Vec<String>,
}

/// Bodies at least this similar count as the same note edited, when a note
/// vanished and another appeared. Similarity is the share of word 3-grams
/// the two bodies have in common, out of the larger one; 0.5 is git's
/// default for rename detection.
pub const RENAME_SIMILARITY: f64 = 0.5;

/// Word 3-grams each side needs, beyond the text it shares with the other
/// notes in the new note's folder (a template's headings), for a
/// similarity rename: a short note, or one that is mostly template, says
/// too little to tell it from another.
const MIN_SHINGLES: usize = 8;

/// With more candidate pairs than this (a checkout that replaces a whole
/// folder), similarity pairing is skipped; renames by identical content
/// still count.
const MAX_PAIRS: usize = 250_000;

/// Make the graph match `notes`, the full current scan of a vault.
///
/// Note nodes are rewritten only when their file hash changed. A note that
/// disappeared and a note that appeared with the same content hash are a
/// **rename**: the node keeps its identity (and everything attached to it
/// that the vault does not own, such as agent memory) and records the old id
/// in `former_ids`. A note edited and moved in one step is a rename too when
/// its body is at least [`RENAME_SIMILARITY`] alike, it kept its file name
/// or its folder, and no other candidate is as close.
///
/// Edges are rebuilt only where they can change: from notes that changed,
/// and from notes with a link whose target names (as an id, a file name or
/// an alias) a note that appeared, vanished, was renamed or changed its
/// aliases. The schema and every write run in one transaction, so a failed
/// sync leaves the previous graph intact; a sync with nothing to change
/// writes nothing.
pub fn sync_vault(relate: &Relate, notes: &[Note]) -> Result<SyncReport, GraphError> {
    sync(relate, notes, &[], false)
}

/// [`sync_vault`] for a vault with canvases: `canvases` are all of them
/// ([`monk_vault::canvas::load_all`]). They are rewritten whenever what
/// they show changed, notes they point at included.
pub fn sync_vault_with(
    relate: &Relate,
    notes: &[Note],
    canvases: &[CanvasIndex],
    full: bool,
) -> Result<SyncReport, GraphError> {
    sync(relate, notes, canvases, full)
}

/// [`sync_vault`], but every note node and every edge is rewritten, even
/// for unchanged files (`monk index --full`, e.g. after upgrading Monk).
pub fn sync_vault_full(relate: &Relate, notes: &[Note]) -> Result<SyncReport, GraphError> {
    sync(relate, notes, &[], true)
}

fn sync(
    relate: &Relate,
    notes: &[Note],
    canvases: &[CanvasIndex],
    full: bool,
) -> Result<SyncReport, GraphError> {
    let rows = relate.query(
        "OPTIONAL MATCH (m:Meta {key: 'index'})
         OPTIONAL MATCH (c:Meta {key: 'canvas'})
         WITH m.version AS version, c.hash AS canvas_hash
         OPTIONAL MATCH (n:Note)
         RETURN version, canvas_hash, n.id AS id, n.hash AS hash, n.props_hash AS props_hash,
                n.former_ids AS former_ids, n.aliases AS aliases",
        &params! {},
    )?;
    let first = |k: &str| rows.first().and_then(|r| r.get(k)).cloned();
    let version = first("version").and_then(|v| v.as_i64());
    let stale = version != Some(INDEX_VERSION);
    let full = full || stale;
    let canvas = CanvasRows::new(canvases);
    let canvas_changed = full
        || first("canvas_hash")
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or_default()
            != canvas.hash;
    let existing: HashMap<String, Known> = rows
        .into_iter()
        .filter_map(|r| {
            let id = r.get("id")?.as_str()?.to_owned();
            let text = |k: &str| {
                r.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let (hash, props_hash) = (text("hash"), text("props_hash"));
            let strings = |k: &str| -> Vec<String> {
                r.get(k)
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let (former_ids, aliases) = (strings("former_ids"), strings("aliases"));
            Some((
                id,
                Known {
                    hash,
                    props_hash,
                    former_ids,
                    aliases,
                },
            ))
        })
        .collect();

    let mut report = SyncReport {
        rebuilt: stale,
        ..SyncReport::default()
    };
    let mut upserts = Vec::new();
    let mut new_notes = Vec::new();
    // Notes whose edges are rebuilt, and link keys whose resolution may
    // have changed.
    let mut dirty: HashSet<&str> = HashSet::new();
    let mut changed_keys: HashSet<String> = HashSet::new();
    for n in notes {
        match existing.get(n.id.as_str()) {
            Some(k) if k.hash == n.hash && k.props_hash != props_hash(n) => {
                // Same file, new types: rewrite the node and its type edge.
                report.updated += 1;
                upserts.push(note_row(n));
                dirty.insert(n.id.as_str());
            }
            Some(k) if k.hash == n.hash => {
                report.unchanged += 1;
                if full {
                    // A newer parser may read the same file differently.
                    upserts.push(note_row(n));
                }
            }
            Some(k) => {
                report.updated += 1;
                upserts.push(note_row(n));
                dirty.insert(n.id.as_str());
                let keys = |aliases: &[String]| -> HashSet<String> {
                    aliases
                        .iter()
                        .flat_map(|a| [link_key(a), a.to_lowercase()])
                        .collect()
                };
                let (old, new) = (keys(&k.aliases), keys(&n.aliases));
                changed_keys.extend(old.symmetric_difference(&new).cloned());
            }
            None => {
                new_notes.push(n);
                upserts.push(note_row(n));
            }
        }
    }
    let current: HashSet<&str> = notes.iter().map(|n| n.id.as_str()).collect();
    let gone: Vec<&str> = existing
        .keys()
        .map(String::as_str)
        .filter(|id| !current.contains(id))
        .collect();

    let mut renames = pair_renames(&existing, &gone, &new_notes);
    let similar = pair_edited_renames(relate, &existing, notes, &gone, &new_notes, &renames)?;
    report.edited_renames = similar.iter().map(|r| r.to.to_owned()).collect();
    renames.extend(similar);
    renames.sort_by(|a, b| a.from.cmp(b.from));
    let renamed_from: HashSet<&str> = renames.iter().map(|r| r.from).collect();
    let removed: Vec<&str> = gone
        .iter()
        .copied()
        .filter(|id| !renamed_from.contains(id))
        .collect();
    report.added = new_notes.len() - renames.len();
    report.removed = removed.len();
    report.renamed = renames
        .iter()
        .map(|r| (r.from.to_owned(), r.to.to_owned()))
        .collect();
    let rename_rows: Vec<Value> = renames
        .iter()
        .map(|r| json!({ "from": r.from, "to": r.to, "former_ids": r.former_ids }))
        .collect();

    // Every name of a note that appeared, vanished or moved.
    for id in &gone {
        changed_keys.extend(name_keys(id, &existing[*id].aliases));
    }
    for n in &new_notes {
        dirty.insert(n.id.as_str());
        changed_keys.extend(name_keys(n.id.as_str(), &n.aliases));
    }
    for n in notes {
        if full
            || (!changed_keys.is_empty()
                && n.links
                    .iter()
                    .any(|l| changed_keys.contains(&link_key(&l.target))))
        {
            dirty.insert(n.id.as_str());
        }
    }

    let resolver = Resolver::new(notes);
    let by_id: HashMap<&str, &Note> = notes.iter().map(|n| (n.id.as_str(), n)).collect();
    let (mut links, mut missing, mut typed) = (Vec::new(), Vec::new(), Vec::new());
    for l in resolver.resolve_all(notes) {
        let row = |to: &str| {
            json!({
                "from": l.from.as_str(),
                "to": to,
                "kind": l.link.kind.as_str(),
                "heading": l.link.heading,
                "alias": l.link.alias,
                "via": l.link.via,
                "order": l.link.order,
                "block": l.link.block,
            })
        };
        let counted = match &l.target {
            Target::Note(_) => &mut report.links,
            Target::Missing(_) => &mut report.missing_links,
        };
        *counted += 1;
        if !dirty.contains(l.from.as_str()) {
            continue;
        }
        match &l.target {
            Target::Note(id) => {
                links.push(row(id.as_str()));
                if let Some(rel) = relation_of(by_id.get(l.from.as_str()).copied(), l.link) {
                    typed.push(json!({
                        "from": l.from.as_str(),
                        "to": id.as_str(),
                        "rel": rel,
                        "via": l.link.via,
                        "locator": if l.link.kind == LinkKind::Cite { l.link.alias.clone() } else { None },
                    }));
                }
            }
            Target::Missing(name) => missing.push(row(name)),
        }
    }
    // Links to attachments: to the `File` they reach, else `Missing`.
    let mut files = Vec::new();
    for n in notes {
        for l in n
            .links
            .iter()
            .filter(|l| monk_vault::is_attachment(&l.target))
        {
            let counted = match &l.file {
                Some(_) => &mut report.links,
                None => &mut report.missing_links,
            };
            *counted += 1;
            if !dirty.contains(n.id.as_str()) {
                continue;
            }
            let row = json!({
                "from": n.id.as_str(),
                "to": l.file.as_deref().unwrap_or(l.target.as_str()),
                "kind": l.kind.as_str(),
                "heading": l.heading,
                "alias": l.alias,
                "via": l.via,
                "order": l.order,
                "block": l.block,
            });
            match &l.file {
                Some(path) => files.push(json!({
                    "link": row,
                    "name": path.rsplit('/').next().unwrap_or(path),
                    "ext": path.rsplit_once('.').map(|(_, e)| e.to_lowercase()),
                })),
                None => missing.push(row),
            }
        }
    }
    report.tags = notes.iter().map(|n| n.tags.len()).sum();
    let tags: Vec<Value> = notes
        .iter()
        .filter(|n| dirty.contains(n.id.as_str()))
        .flat_map(|n| {
            n.tags
                .iter()
                .map(move |t| json!({ "from": n.id.as_str(), "name": t }))
        })
        .collect();
    let types: Vec<Value> = notes
        .iter()
        .filter(|n| dirty.contains(n.id.as_str()))
        .filter_map(|n| Some(json!({ "from": n.id.as_str(), "name": n.note_type.as_ref()? })))
        .collect();
    let days: Vec<Value> = notes
        .iter()
        .filter(|n| dirty.contains(n.id.as_str()))
        .flat_map(|n| {
            n.days
                .iter()
                .map(move |d| json!({ "from": n.id.as_str(), "day": d.day, "via": d.via }))
        })
        .collect();
    let blocks: Vec<Value> = notes
        .iter()
        .filter(|n| dirty.contains(n.id.as_str()))
        .flat_map(|n| {
            n.blocks.iter().map(move |b| {
                json!({
                    "note": n.id.as_str(),
                    "node": {
                        "id": format!("{}#^{}", n.id.as_str(), b.id),
                        "note_id": n.id.as_str(),
                        "block_id": b.id,
                        "line": b.line,
                        "text": b.text,
                    },
                })
            })
        })
        .collect();
    let tasks: Vec<Value> = notes
        .iter()
        .filter(|n| dirty.contains(n.id.as_str()))
        .flat_map(|n| {
            n.tasks.iter().enumerate().map(move |(i, t)| {
                let id = format!("{}#{}", n.id.as_str(), i + 1);
                json!({
                    "note": n.id.as_str(),
                    "due": t.due,
                    "node": {
                        "id": id,
                        "note_id": n.id.as_str(),
                        "ordinal": i + 1,
                        "line": t.line,
                        "text": t.text,
                        "status": t.status.as_str(),
                        "mark": t.mark,
                        "due": t.due,
                        "scheduled": t.scheduled,
                        "start": t.start,
                        "done": t.done,
                        "block": t.block,
                    },
                })
            })
        })
        .collect();
    let mut dirty: Vec<&str> = dirty.into_iter().collect();
    dirty.sort_unstable();

    if !stale
        && upserts.is_empty()
        && rename_rows.is_empty()
        && removed.is_empty()
        && dirty.is_empty()
        && !canvas_changed
    {
        return Ok(report);
    }
    let mut statements: Vec<&str> = schema::STATEMENTS.to_vec();
    statements.extend_from_slice(&[
        // Renames first, so the MERGE below finds the moved node.
        "UNWIND $renames AS r
             MATCH (n:Note {id: r.from})
             SET n.id = r.to, n.former_ids = r.former_ids",
        "MATCH (n:Note)-[:HAS_TASK|HAS_BLOCK]->(t) WHERE n.id IN $removed DETACH DELETE t",
        "MATCH (n:Note) WHERE n.id IN $removed DETACH DELETE n",
        // The node's properties are replaced as a whole, so a property
        // removed from the frontmatter leaves the node too; only what the
        // vault does not own (`former_ids`) is carried over.
        "UNWIND $notes AS r
             MERGE (n:Note {id: r.id})
             WITH n, r, n.former_ids AS former
             SET n = r.node, n.former_ids = former, n.indexed_at = datetime()",
        DELETE_EDGES.as_str(),
        "MATCH (a:Note)-[:HAS_TASK|HAS_BLOCK]->(t) WHERE a.id IN $dirty DETACH DELETE t",
        "UNWIND $links AS l
             MATCH (a:Note {id: l.from}) MATCH (b:Note {id: l.to})
             CREATE (a)-[:LINKS_TO {kind: l.kind, heading: l.heading, alias: l.alias,
                                    via: l.via, order: l.order, block: l.block}]->(b)",
        "UNWIND $missing AS l
             MATCH (a:Note {id: l.from}) MERGE (m:Missing {name: l.to})
             CREATE (a)-[:LINKS_TO {kind: l.kind, heading: l.heading, alias: l.alias,
                                    via: l.via, order: l.order, block: l.block}]->(m)",
        TYPED_EDGES_MARK,
        "UNWIND $types AS t
             MATCH (a:Note {id: t.from}) MERGE (y:Type {name: t.name})
             CREATE (a)-[:OF_TYPE]->(y)",
        "UNWIND $tags AS t
             MATCH (a:Note {id: t.from}) MERGE (g:Tag {name: t.name})
             CREATE (a)-[:TAGGED]->(g)",
        "UNWIND $files AS f
             MATCH (a:Note {id: f.link.from}) MERGE (x:File {path: f.link.to})
             SET x.name = f.name, x.ext = f.ext
             CREATE (a)-[:LINKS_TO {kind: f.link.kind, heading: f.link.heading,
                                    alias: f.link.alias, via: f.link.via,
                                    order: f.link.order}]->(x)",
        "UNWIND $blocks AS b
             MATCH (a:Note {id: b.note})
             CREATE (a)-[:HAS_BLOCK]->(k:Block)
             SET k = b.node",
        "UNWIND $days AS d
             MATCH (a:Note {id: d.from}) MERGE (x:Date {day: d.day})
             CREATE (a)-[:ON_DAY {via: d.via}]->(x)",
        "UNWIND $tasks AS t
             MATCH (a:Note {id: t.note})
             CREATE (a)-[:HAS_TASK]->(k:Task)
             SET k = t.node",
        "UNWIND $tasks AS t
             WITH t WHERE t.due IS NOT NULL
             MATCH (k:Task {id: t.node.id}) MERGE (x:Date {day: t.due})
             CREATE (k)-[:DUE_ON]->(x)",
    ]);
    // The typed edges go where the marker is, after `LINKS_TO`.
    if let Some(at) = statements.iter().position(|s| *s == TYPED_EDGES_MARK) {
        statements.splice(at..=at, TYPED_EDGES.iter().map(String::as_str));
    }
    if canvas_changed {
        statements.extend_from_slice(CANVAS_STATEMENTS);
    }
    statements.extend_from_slice(&[
        // A canvas edge's ends are always on a canvas too, so `CONTAINS`
        // is enough to keep a node.
        "MATCH (m:Missing) WHERE NOT EXISTS { (m)<-[:LINKS_TO|CONTAINS]-() } DETACH DELETE m",
        "MATCH (x:File) WHERE NOT EXISTS { (x)<-[:LINKS_TO|CONTAINS]-() } DETACH DELETE x",
        "MATCH (x:Date) WHERE NOT EXISTS { (x)<-[:ON_DAY|DUE_ON]-() } DELETE x",
        "MATCH (g:Tag) WHERE NOT EXISTS { (g)<-[:TAGGED]-() } DELETE g",
        "MATCH (y:Type) WHERE NOT EXISTS { (y)<-[:OF_TYPE]-() } DELETE y",
        "MERGE (m:Meta {key: 'index'}) SET m.version = $version",
    ]);
    relate.transaction(
        &statements,
        &params! {
            "renames" => rename_rows,
            "removed" => removed,
            "dirty" => dirty,
            "notes" => upserts,
            "links" => links,
            "missing" => missing,
            "typed" => typed,
            "tags" => tags,
            "types" => types,
            "days" => days,
            "files" => files,
            "blocks" => blocks,
            "tasks" => tasks,
            "version" => INDEX_VERSION,
            "canvases" => canvas.nodes,
            "canvas_notes" => canvas.notes,
            "canvas_files" => canvas.files,
            "canvas_missing" => canvas.missing,
            "canvas_edges" => canvas.edges,
            "canvas_hash" => canvas.hash,
        },
    )?;
    Ok(report)
}

/// Rewrites every canvas: they are few and small, and what one shows can
/// change without its file changing (a note it shows is deleted).
const CANVAS_STATEMENTS: &[&str] = &[
    "MATCH ()-[e:CANVAS_EDGE]->() DELETE e",
    "MATCH (c:Canvas) DETACH DELETE c",
    "UNWIND $canvases AS c CREATE (x:Canvas) SET x = c",
    "UNWIND $canvas_notes AS r
         MATCH (c:Canvas {path: r.canvas}) MATCH (n:Note {id: r.key})
         CREATE (c)-[:CONTAINS {node: r.node, via: r.via}]->(n)",
    "UNWIND $canvas_files AS r
         MATCH (c:Canvas {path: r.canvas}) MERGE (x:File {path: r.key})
         SET x.name = r.name, x.ext = r.ext
         CREATE (c)-[:CONTAINS {node: r.node, via: r.via}]->(x)",
    "UNWIND $canvas_missing AS r
         MATCH (c:Canvas {path: r.canvas}) MERGE (m:Missing {name: r.key})
         CREATE (c)-[:CONTAINS {node: r.node, via: r.via}]->(m)",
    "UNWIND $canvas_edges AS e
         MATCH (c:Canvas {path: e.canvas})-[:CONTAINS {node: e.from, via: 'file'}]->(a)
         MATCH (c)-[:CONTAINS {node: e.to, via: 'file'}]->(b)
         CREATE (a)-[:CANVAS_EDGE {canvas: e.canvas, id: e.id, label: e.label}]->(b)",
    "MERGE (m:Meta {key: 'canvas'}) SET m.hash = $canvas_hash",
];

/// The parameters [`CANVAS_STATEMENTS`] take.
struct CanvasRows {
    nodes: Vec<Value>,
    notes: Vec<Value>,
    files: Vec<Value>,
    missing: Vec<Value>,
    edges: Vec<Value>,
    hash: String,
}

impl CanvasRows {
    fn new(canvases: &[CanvasIndex]) -> CanvasRows {
        let mut rows = CanvasRows {
            nodes: Vec::new(),
            notes: Vec::new(),
            files: Vec::new(),
            missing: Vec::new(),
            edges: Vec::new(),
            hash: String::new(),
        };
        for c in canvases {
            let of = |kind: &str| -> Vec<&str> {
                c.canvas
                    .nodes
                    .iter()
                    .filter(|n| n.kind == kind)
                    .filter_map(|n| match kind {
                        "text" => n.text.as_deref(),
                        "group" => n.label.as_deref(),
                        _ => n.url.as_deref(),
                    })
                    .collect()
            };
            rows.nodes.push(json!({
                "path": c.path,
                "name": c.name,
                "nodes": c.canvas.nodes.len(),
                "edges": c.canvas.edges.len(),
                "cards": of("text"),
                "groups": of("group"),
                "urls": of("link"),
            }));
            let refs = c
                .files
                .iter()
                .map(|(node, p)| (node, p, "file"))
                .chain(c.links.iter().map(|(node, p)| (node, p, "link")));
            for (node, points, via) in refs {
                let base =
                    |key: &str| json!({ "canvas": c.path, "node": node, "via": via, "key": key });
                match points {
                    Points::Note(id) => rows.notes.push(base(id)),
                    Points::Missing(name) => rows.missing.push(base(name)),
                    Points::File(path) => {
                        let mut row = base(path);
                        let name = path.rsplit('/').next().unwrap_or(path);
                        let ext = name.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase();
                        row["name"] = json!(name);
                        row["ext"] = json!(ext);
                        rows.files.push(row);
                    }
                }
            }
            for (id, from, to, label) in &c.edges {
                rows.edges.push(json!({
                    "canvas": c.path, "id": id, "from": from, "to": to, "label": label,
                }));
            }
        }
        let all = json!([rows.nodes, rows.notes, rows.files, rows.missing, rows.edges]);
        rows.hash = blake3::hash(all.to_string().as_bytes())
            .to_hex()
            .to_string();
        rows
    }
}

struct Rename<'a> {
    from: &'a str,
    to: &'a str,
    former_ids: Vec<String>,
}

impl<'a> Rename<'a> {
    fn new(existing: &HashMap<String, Known>, from: &'a str, to: &'a str) -> Self {
        // History of every name the note had, oldest first, without its
        // current one (a note can be renamed back).
        let mut former_ids = existing[from].former_ids.clone();
        former_ids.push(from.to_owned());
        let mut seen = HashSet::new();
        former_ids.retain(|f| f != to && seen.insert(f.clone()));
        Rename {
            from,
            to,
            former_ids,
        }
    }
}

/// Pair notes that vanished with notes that appeared whose content changed
/// a little on the way: same file name or same folder, bodies at least
/// [`RENAME_SIMILARITY`] alike, and each the other's single best match.
/// Anything ambiguous stays a plain add and remove.
fn pair_edited_renames<'a>(
    relate: &Relate,
    existing: &HashMap<String, Known>,
    notes: &[Note],
    gone: &[&'a str],
    new_notes: &[&'a Note],
    exact: &[Rename<'a>],
) -> Result<Vec<Rename<'a>>, GraphError> {
    let paired_from: HashSet<&str> = exact.iter().map(|r| r.from).collect();
    let paired_to: HashSet<&str> = exact.iter().map(|r| r.to).collect();
    let olds: Vec<&'a str> = gone
        .iter()
        .copied()
        .filter(|id| !paired_from.contains(id))
        .collect();
    let news: Vec<&'a Note> = new_notes
        .iter()
        .copied()
        .filter(|n| !paired_to.contains(n.id.as_str()))
        .collect();
    if olds.is_empty() || news.is_empty() || olds.len() * news.len() > MAX_PAIRS {
        return Ok(Vec::new());
    }
    // Old bodies are only fetched when there is something to compare.
    let old_bodies: HashMap<String, HashSet<String>> = relate
        .query(
            "MATCH (n:Note) WHERE n.id IN $ids RETURN n.id AS id, n.body AS body",
            &params! { "ids" => olds },
        )?
        .into_iter()
        .filter_map(|r| {
            let id = r.get("id")?.as_str()?.to_owned();
            let body = r.get("body").and_then(Value::as_str).unwrap_or_default();
            Some((id, shingles(body)))
        })
        .collect();
    let new_shingles: Vec<HashSet<String>> = news.iter().map(|n| shingles(&n.body)).collect();

    // In how many current notes of each candidate's folder a 3-gram
    // occurs: what a new note shares with its siblings is template text.
    let folder = |id: &str| id.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
    let wanted: HashSet<String> = news.iter().map(|n| folder(n.id.as_str())).collect();
    let mut in_folder: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for n in notes {
        let f = folder(n.id.as_str());
        if wanted.contains(&f) {
            let counts = in_folder.entry(f).or_default();
            for sh in shingles(&n.body) {
                *counts.entry(sh).or_default() += 1;
            }
        }
    }

    // Every eligible pair with its score.
    let mut scores: Vec<(usize, usize, f64)> = Vec::new();
    for (i, old) in olds.iter().enumerate() {
        let Some(a) = old_bodies.get(*old) else {
            continue;
        };
        for (j, new) in news.iter().enumerate() {
            if !same_name_or_folder(old, new.id.as_str()) {
                continue;
            }
            let b = &new_shingles[j];
            let counts = &in_folder[&folder(new.id.as_str())];
            // Occurs in a sibling: present in the folder beyond this note.
            let shared =
                |sh: &String| counts.get(sh).copied().unwrap_or(0) > usize::from(b.contains(sh));
            let a: HashSet<String> = a.iter().filter(|sh| !shared(sh)).cloned().collect();
            let b: HashSet<String> = b.iter().filter(|sh| !shared(sh)).cloned().collect();
            if a.len() < MIN_SHINGLES || b.len() < MIN_SHINGLES {
                continue;
            }
            let score = similarity(&a, &b);
            if score >= RENAME_SIMILARITY {
                scores.push((i, j, score));
            }
        }
    }
    // Keep a pair only if it is the unique best for both sides.
    let unique_best = |side: &dyn Fn(&(usize, usize, f64)) -> usize, k: usize| {
        let mut best: Option<(usize, usize, f64)> = None;
        let mut tied = false;
        for s in scores.iter().filter(|s| side(s) == k) {
            match best {
                Some(b) if s.2 == b.2 => tied = true,
                Some(b) if s.2 < b.2 => {}
                _ => {
                    best = Some(*s);
                    tied = false;
                }
            }
        }
        if tied { None } else { best.map(|b| (b.0, b.1)) }
    };
    let mut renames = Vec::new();
    for (i, old) in olds.iter().enumerate() {
        let Some((_, j)) = unique_best(&|s| s.0, i) else {
            continue;
        };
        if unique_best(&|s| s.1, j) == Some((i, j)) {
            renames.push(Rename::new(existing, old, news[j].id.as_str()));
        }
    }
    Ok(renames)
}

/// A move keeps the file name, a rename keeps the folder; changing both
/// while also editing is too much to guess at.
fn same_name_or_folder(a: &str, b: &str) -> bool {
    let split = |id: &str| match id.rsplit_once('/') {
        Some((dir, name)) => (dir.to_owned(), name.to_lowercase()),
        None => (String::new(), id.to_lowercase()),
    };
    let ((da, na), (db, nb)) = (split(a), split(b));
    na == nb || da == db
}

/// Word 3-grams (single words for notes under three words), lowercased.
fn shingles(text: &str) -> HashSet<String> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    words.windows(3).map(|w| w.join(" ")).collect()
}

fn similarity(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    a.intersection(b).count() as f64 / a.len().max(b.len()) as f64
}

/// Pair notes that vanished with notes that appeared, by content hash.
/// Only one-to-one matches count: two identical files appearing (or
/// vanishing) at once are ambiguous, and are treated as plain adds and
/// removes rather than guessed at.
fn pair_renames<'a>(
    existing: &HashMap<String, Known>,
    gone: &[&'a str],
    new_notes: &[&'a Note],
) -> Vec<Rename<'a>> {
    let mut gone_by_hash: HashMap<&str, Vec<&'a str>> = HashMap::new();
    for id in gone {
        gone_by_hash
            .entry(existing[*id].hash.as_str())
            .or_default()
            .push(id);
    }
    let mut new_by_hash: HashMap<&str, Vec<&'a Note>> = HashMap::new();
    for n in new_notes {
        new_by_hash.entry(n.hash.as_str()).or_default().push(n);
    }
    let mut renames: Vec<Rename<'a>> = gone_by_hash
        .iter()
        .filter_map(
            |(hash, olds)| match (olds.as_slice(), new_by_hash.get(hash)?.as_slice()) {
                ([from], [to]) => Some(Rename::new(existing, from, to.id.as_str())),
                _ => None,
            },
        )
        .collect();
    renames.sort_by(|a, b| a.from.cmp(b.from));
    renames
}

fn note_row(n: &Note) -> Value {
    let mut node = serde_json::Map::new();
    node.insert("id".into(), json!(n.id.as_str()));
    node.insert("path".into(), json!(n.path));
    node.insert("title".into(), json!(n.title));
    node.insert("tags".into(), json!(n.tags));
    node.insert("aliases".into(), json!(n.aliases));
    node.insert("body".into(), json!(n.body));
    // Nested maps are not valid property values; keep the raw JSON.
    node.insert("frontmatter".into(), json!(n.frontmatter.to_string()));
    node.insert("hash".into(), json!(n.hash));
    node.insert("props_hash".into(), json!(props_hash(n)));
    node.insert("word_count".into(), json!(n.word_count));
    node.insert("base_blocks".into(), json!(n.base_blocks));
    node.insert("callouts".into(), json!(n.callouts));
    node.insert("footnotes".into(), json!(n.footnotes));
    node.insert("highlights".into(), json!(n.highlights));
    node.insert("type".into(), json!(n.note_type));
    for p in &n.props {
        node.insert(format!("{PROP_PREFIX}{}", p.key), property_value(&p.value));
    }
    json!({ "id": n.id.as_str(), "node": node })
}

/// Typed frontmatter properties are stored on the note node under this
/// prefix (`rating` -> `p_rating`), so they never clash with Monk's own.
pub const PROP_PREFIX: &str = "p_";

/// A digest of what the scan's types made of the note: its type and its
/// typed properties.
fn props_hash(n: &Note) -> String {
    // What the vault around the note makes of it: types, daily-note
    // settings, and which attachments its links reach.
    let files: Vec<&Option<String>> = n.links.iter().map(|l| &l.file).collect();
    let typed = json!({ "type": n.note_type, "props": n.props, "days": n.days, "files": files });
    blake3::hash(typed.to_string().as_bytes())
        .to_hex()
        .to_string()
}

/// A property value the graph can hold: a scalar or a list of one kind of
/// scalar. Anything else (a map, a mixed or nested list) is kept as JSON
/// text.
fn property_value(v: &Value) -> Value {
    let kind = |v: &Value| match v {
        Value::String(_) => Some(0),
        Value::Number(_) => Some(1),
        Value::Bool(_) => Some(2),
        _ => None,
    };
    match v {
        Value::Null | Value::String(_) | Value::Number(_) | Value::Bool(_) => v.clone(),
        Value::Array(items) => {
            let first = items.first().and_then(kind);
            if first.is_some() && items.iter().all(|i| kind(i) == first) {
                v.clone()
            } else {
                Value::String(v.to_string())
            }
        }
        Value::Object(_) => Value::String(v.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shingle_similarity() {
        let a = shingles("one two three four five six seven eight nine ten");
        // A sentence added to a short note keeps most of it.
        let b = shingles("one two three four five six seven eight nine ten and a bit more");
        assert!(similarity(&a, &b) >= RENAME_SIMILARITY);
        // A short stub inside a long note is not the same note.
        let words: String = (0..40).map(|i| format!(" w{i}")).collect();
        let long = shingles(&format!("one two three four{words}"));
        assert!(similarity(&shingles("one two three four"), &long) < RENAME_SIMILARITY);
        let c = shingles("something else entirely written here today");
        assert!(similarity(&a, &c) < 0.1);
        assert_eq!(similarity(&shingles(""), &shingles("")), 0.0);
    }

    #[test]
    fn name_or_folder_guard() {
        assert!(same_name_or_folder("Inbox/Idea", "Projects/Idea"));
        assert!(same_name_or_folder("Projects/Idea", "Projects/Better idea"));
        assert!(same_name_or_folder("Idea", "idea"));
        assert!(!same_name_or_folder("Inbox/Idea", "Projects/Plan"));
    }
}
