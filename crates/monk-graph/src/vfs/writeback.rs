//! Cypher write-back (docs/vfs.md, docs/adr/0034): run a write in a
//! transaction that is always rolled back, read what it changed, and map
//! that onto file edits ([`super::roundtrip`]). The graph is never written
//! by a projected write: the edits are reviewed and applied to the files,
//! and the files are projected again.
//!
//! How the change is read, inside the one transaction:
//!
//! 1. every node and relationship is stamped with its keys and labels
//!    (`__keys`, `__labels`) and a copy of each value (`__b_<key>`);
//! 2. the element ids that exist are read;
//! 3. the write runs;
//! 4. what has no stamp was created, what lost an id was deleted, and what
//!    differs from its copy was changed;
//! 5. the transaction is rolled back, and the deleted elements are read as
//!    they were.
//!
//! Every statement here is fixed text; the write's own values travel as
//! its `$params`.

use std::collections::{BTreeMap, HashSet};

use monk_core::Note;
use monk_vault::Vault;
use serde_json::{Map, Value};

use crate::relate::{Params, Relate, Row};
use crate::{GraphError, params};

/// What one write changed, as the graph saw it before the rollback.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Delta {
    /// Nodes the write created.
    pub created_nodes: Vec<NodeCreated>,
    /// Nodes it changed: properties set or removed, labels changed.
    pub changed_nodes: Vec<NodeChanged>,
    /// Nodes it deleted, as they were.
    pub deleted_nodes: Vec<NodeDeleted>,
    /// Relationships it created.
    pub created_rels: Vec<RelCreated>,
    /// Relationships whose properties it changed.
    pub changed_rels: Vec<RelChanged>,
    /// Relationships it deleted, as they were.
    pub deleted_rels: Vec<RelDeleted>,
    /// Nodes whose properties were replaced wholesale (`SET n = {...}`).
    pub replaced: Vec<End>,
}

impl Delta {
    /// Whether the write changed nothing.
    pub fn is_empty(&self) -> bool {
        self.created_nodes.is_empty()
            && self.changed_nodes.is_empty()
            && self.deleted_nodes.is_empty()
            && self.created_rels.is_empty()
            && self.changed_rels.is_empty()
            && self.deleted_rels.is_empty()
            && self.replaced.is_empty()
    }

    /// How many elements changed.
    pub fn len(&self) -> usize {
        self.created_nodes.len()
            + self.changed_nodes.len()
            + self.deleted_nodes.len()
            + self.created_rels.len()
            + self.changed_rels.len()
            + self.deleted_rels.len()
            + self.replaced.len()
    }
}

/// A node by what names it: its labels and its key (`id` for a note,
/// heading, task or block; `path` for a file or canvas; `name` for a tag,
/// missing note or type; `day` for a date; `key` for an entity).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct End {
    /// The element id, within this write.
    pub eid: String,
    /// Its labels.
    pub labels: Vec<String>,
    /// Its key, as it was before the write (for a node the write created,
    /// as created).
    pub key: Option<String>,
}

impl End {
    /// Whether it has `label`.
    pub fn is(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l == label)
    }
}

impl std::fmt::Display for End {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let labels: String = self.labels.iter().map(|l| format!(":{l}")).collect();
        match &self.key {
            Some(k) => write!(f, "({labels} {k:?})"),
            None => write!(f, "({labels})"),
        }
    }
}

/// A node the write created.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeCreated {
    /// The node.
    pub node: End,
    /// Its properties.
    pub props: Map<String, Value>,
}

/// One property's change.
#[derive(Debug, Clone, PartialEq)]
pub struct PropChange {
    /// The property.
    pub key: String,
    /// Its value before (`Null`: it had none).
    pub before: Value,
    /// Its value after (`Null`: removed).
    pub after: Value,
}

/// A node the write changed.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeChanged {
    /// The node, with its labels before the write.
    pub node: End,
    /// Its labels after the write.
    pub labels_after: Vec<String>,
    /// The properties set or removed.
    pub props: Vec<PropChange>,
}

/// A node the write deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeDeleted {
    /// The node.
    pub node: End,
    /// Its properties before the write (without `body` or `embedding`).
    pub props: Map<String, Value>,
}

/// A relationship the write created.
#[derive(Debug, Clone, PartialEq)]
pub struct RelCreated {
    /// Its type (`LINKS_TO`, `TAGGED`, ...).
    pub ty: String,
    /// Where it starts.
    pub from: End,
    /// Where it ends.
    pub to: End,
    /// Its properties.
    pub props: Map<String, Value>,
}

/// A relationship whose properties the write changed.
#[derive(Debug, Clone, PartialEq)]
pub struct RelChanged {
    /// Its type.
    pub ty: String,
    /// Where it starts.
    pub from: End,
    /// Where it ends.
    pub to: End,
    /// The properties set or removed.
    pub props: Vec<PropChange>,
}

/// A relationship the write deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct RelDeleted {
    /// Its type.
    pub ty: String,
    /// Where it started.
    pub from: End,
    /// Where it ended.
    pub to: End,
    /// Its properties.
    pub props: Map<String, Value>,
}

/// A write-back failed before it could be planned.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The statement cannot be tried.
    #[error("{0}")]
    Statement(String),
    /// The graph failed.
    #[error(transparent)]
    Graph(#[from] GraphError),
    /// Reading the vault failed.
    #[error(transparent)]
    Edit(#[from] monk_vault::EditError),
}

/// A node's key, as it was before the write (the `__b_` copies), else as
/// it is: `x` is the variable.
fn key_of(x: &str) -> String {
    let k = |p: &str| format!("{x}.`__b_{p}`, {x}.{p}");
    format!(
        "coalesce({}, {}, {}, {}, {})",
        k("id"),
        k("key"),
        k("path"),
        k("name"),
        k("day")
    )
}

/// The statements that stamp the graph before the write: keys, labels and
/// a copy of each value (a chunk's embedding is left out: it is large, and
/// a write to it is refused by label anyway).
const STAMP: [&str; 2] = [
    "MATCH (n) SET n.`__keys` = keys(n), n.`__labels` = labels(n) \
     WITH n UNWIND n.`__keys` AS k WITH n, k WHERE k <> 'embedding' SET n['__b_' + k] = n[k]",
    "MATCH ()-[r]->() SET r.`__keys` = keys(r) WITH r UNWIND r.`__keys` AS k SET r['__b_' + k] = r[k]",
];
const NODE_IDS: &str = "MATCH (n) RETURN collect(elementId(n)) AS ids";
const REL_IDS: &str = "MATCH ()-[r]->() RETURN collect(elementId(r)) AS ids";

/// The changed properties of `x` (a node or a relationship), as
/// `[[key, before, after]]`.
fn changed_props(x: &str) -> String {
    format!(
        "[k IN keys({x}) WHERE NOT k STARTS WITH '__' AND (NOT k IN {x}.`__keys` OR {x}[k] <> {x}['__b_' + k]) \
         | [k, {x}['__b_' + k], {x}[k]]] + \
         [k IN {x}.`__keys` WHERE NOT k STARTS WITH '__' AND {x}[k] IS NULL | [k, {x}['__b_' + k], null]]"
    )
}

/// Run `cypher` in a rolled-back transaction and read what it changed.
pub fn capture(relate: &Relate, cypher: &str, params: &Params) -> Result<Delta, WriteError> {
    let cypher = cypher.trim().trim_end_matches(';').trim();
    if cypher.is_empty() {
        return Err(WriteError::Statement("no statement".into()));
    }
    if cypher.contains("__") {
        return Err(WriteError::Statement(
            "names starting with `__` are kept for the write-back's own bookkeeping".into(),
        ));
    }
    if params.keys().any(|k| k.starts_with("__")) {
        return Err(WriteError::Statement(
            "parameters starting with `__` are kept for the write-back".into(),
        ));
    }
    let created_nodes = format!(
        "MATCH (n) WHERE n.`__keys` IS NULL \
         RETURN elementId(n) AS eid, labels(n) AS labels, {} AS key, properties(n) AS props",
        key_of("n")
    );
    let changed_nodes = format!(
        "MATCH (n) WHERE n.`__keys` IS NOT NULL WITH n, {} AS props \
         WHERE size(props) > 0 OR labels(n) <> n.`__labels` \
         RETURN elementId(n) AS eid, n.`__labels` AS labels, labels(n) AS after, {} AS key, props",
        changed_props("n"),
        key_of("n")
    );
    let ends = format!(
        "elementId(a) AS a_eid, labels(a) AS a_labels, {} AS a_key, \
         elementId(b) AS b_eid, labels(b) AS b_labels, {} AS b_key",
        key_of("a"),
        key_of("b")
    );
    let created_rels = format!(
        "MATCH (a)-[r]->(b) WHERE r.`__keys` IS NULL \
         RETURN type(r) AS type, properties(r) AS props, {ends}"
    );
    let changed_rels = format!(
        "MATCH (a)-[r]->(b) WHERE r.`__keys` IS NOT NULL WITH a, r, b, {} AS props \
         WHERE size(props) > 0 RETURN type(r) AS type, props, {ends}",
        changed_props("r")
    );
    let mut statements: Vec<&str> = STAMP.to_vec();
    statements.extend([NODE_IDS, REL_IDS, cypher, NODE_IDS, REL_IDS]);
    statements.extend([
        created_nodes.as_str(),
        changed_nodes.as_str(),
        created_rels.as_str(),
        changed_rels.as_str(),
    ]);
    let results = relate.dry_run(&statements, params)?;
    let [
        _,
        _,
        nodes_before,
        rels_before,
        _,
        nodes_after,
        rels_after,
        created_n,
        changed_n,
        created_r,
        changed_r,
    ] = <[Vec<Row>; 11]>::try_from(results).map_err(|r| GraphError::Failed {
        status: None,
        stderr: format!("the dry run gave {} results, not 11", r.len()),
    })?;
    let ids = |rows: &[Row]| -> HashSet<String> {
        rows.first()
            .and_then(|r| r.get("ids"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let (nodes_before, nodes_after) = (ids(&nodes_before), ids(&nodes_after));
    let (rels_before, rels_after) = (ids(&rels_before), ids(&rels_after));

    let mut delta = Delta::default();
    for row in &created_n {
        let node = end(row, "");
        if nodes_before.contains(&node.eid) {
            // Its stamp is gone but it is not new: `SET n = {...}`.
            delta.replaced.push(node);
        } else {
            delta.created_nodes.push(NodeCreated {
                node,
                props: clean(obj(row, "props")),
            });
        }
    }
    for row in &changed_n {
        delta.changed_nodes.push(NodeChanged {
            node: end(row, ""),
            labels_after: strings(row.get("after")),
            props: prop_changes(row.get("props")),
        });
    }
    for row in &created_r {
        delta.created_rels.push(RelCreated {
            ty: text(row, "type"),
            from: end(row, "a_"),
            to: end(row, "b_"),
            props: clean(obj(row, "props")),
        });
    }
    for row in &changed_r {
        delta.changed_rels.push(RelChanged {
            ty: text(row, "type"),
            from: end(row, "a_"),
            to: end(row, "b_"),
            props: prop_changes(row.get("props")),
        });
    }

    // What was deleted, read as it was now that the write is rolled back.
    let gone_nodes: Vec<&String> = nodes_before.difference(&nodes_after).collect();
    if !gone_nodes.is_empty() {
        let rows = relate.query(
            &format!(
                "MATCH (n) WHERE elementId(n) IN $ids \
                 RETURN elementId(n) AS eid, labels(n) AS labels, {} AS key, \
                 [k IN keys(n) WHERE NOT k IN ['body', 'embedding'] | [k, n[k]]] AS props",
                key_of("n")
            ),
            &params! { "ids" => gone_nodes },
        )?;
        for row in &rows {
            delta.deleted_nodes.push(NodeDeleted {
                node: end(row, ""),
                props: pairs(row.get("props")),
            });
        }
    }
    let gone_rels: Vec<&String> = rels_before.difference(&rels_after).collect();
    if !gone_rels.is_empty() {
        let rows = relate.query(
            &format!(
                "MATCH (a)-[r]->(b) WHERE elementId(r) IN $ids \
                 RETURN type(r) AS type, properties(r) AS props, {ends}"
            ),
            &params! { "ids" => gone_rels },
        )?;
        for row in &rows {
            delta.deleted_rels.push(RelDeleted {
                ty: text(row, "type"),
                from: end(row, "a_"),
                to: end(row, "b_"),
                props: clean(obj(row, "props")),
            });
        }
    }
    Ok(delta)
}

/// The notes' hashes as the graph has them, by id.
pub(crate) fn graph_hashes(
    relate: &Relate,
    ids: &[&str],
) -> Result<BTreeMap<String, String>, GraphError> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let rows = relate.query(
        "UNWIND $ids AS id MATCH (n:Note {id: id}) RETURN n.id AS id, n.hash AS hash",
        &params! { "ids" => ids },
    )?;
    Ok(rows
        .iter()
        .map(|r| (text(r, "id"), text(r, "hash")))
        .collect())
}

/// Plan a Cypher write as file edits: see [`super::roundtrip::plan`].
pub fn plan_write(
    vault: &Vault,
    notes: &[Note],
    files: &[String],
    relate: &Relate,
    cypher: &str,
    params: &Params,
) -> Result<super::WritePlan, WriteError> {
    let delta = capture(relate, cypher, params)?;
    super::roundtrip::plan(vault, notes, files, relate, &delta)
}

fn text(row: &Row, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn obj(row: &Row, key: &str) -> Map<String, Value> {
    match row.get(key) {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    }
}

/// Without the write-back's own `__` properties.
fn clean(mut m: Map<String, Value>) -> Map<String, Value> {
    m.retain(|k, _| !k.starts_with("__"));
    m
}

/// `[[key, value], ...]` as a map.
fn pairs(v: Option<&Value>) -> Map<String, Value> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_array)
                .filter_map(|p| Some((p.first()?.as_str()?.to_owned(), p.get(1)?.clone())))
                .collect()
        })
        .unwrap_or_default()
}

fn end(row: &Row, prefix: &str) -> End {
    End {
        eid: text(row, &format!("{prefix}eid")),
        labels: strings(row.get(&format!("{prefix}labels"))),
        key: row.get(&format!("{prefix}key")).and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Null => None,
            other => Some(other.to_string()),
        }),
    }
}

fn prop_changes(v: Option<&Value>) -> Vec<PropChange> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_array)
                .filter_map(|c| {
                    Some(PropChange {
                        key: c.first()?.as_str()?.to_owned(),
                        before: c.get(1).cloned().unwrap_or(Value::Null),
                        after: c.get(2).cloned().unwrap_or(Value::Null),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}
