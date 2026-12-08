//! Project a scanned vault into the harness graph.

use std::collections::{HashMap, HashSet};

use monk_core::Note;
use monk_vault::{Resolver, Target};
use serde_json::{Value, json};

use crate::{GraphError, Relate, params, schema};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub removed: usize,
    /// `(old id, new id)` for notes whose file moved or was renamed. They
    /// are not counted in `added` or `removed`.
    pub renamed: Vec<(String, String)>,
    pub links: usize,
    pub missing_links: usize,
    pub tags: usize,
}

/// What the graph already holds about a note.
struct Known {
    hash: String,
    former_ids: Vec<String>,
}

/// Make the graph match `notes`, the full current scan of a vault.
///
/// Note nodes are rewritten only when their file hash changed. A note that
/// disappeared and a note that appeared with the same content hash are a
/// **rename**: the node keeps its identity (and everything attached to it
/// that the vault does not own, such as agent memory) and records the old id
/// in `former_ids`. Edges are rebuilt from scratch every time, because a new
/// note can resolve a link written in an unchanged one. Everything after the
/// schema step runs in one transaction, so a failed sync leaves the previous
/// graph intact.
pub fn sync_vault(relate: &Relate, notes: &[Note]) -> Result<SyncReport, GraphError> {
    schema::ensure(relate)?;

    let existing: HashMap<String, Known> = relate
        .query(
            "MATCH (n:Note) RETURN n.id AS id, n.hash AS hash, n.former_ids AS former_ids",
            &params! {},
        )?
        .into_iter()
        .filter_map(|r| {
            let id = r.get("id")?.as_str()?.to_owned();
            let hash = r
                .get("hash")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let former_ids = r
                .get("former_ids")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            Some((id, Known { hash, former_ids }))
        })
        .collect();

    let mut report = SyncReport::default();
    let mut upserts = Vec::new();
    let mut new_notes = Vec::new();
    for n in notes {
        match existing.get(n.id.as_str()) {
            Some(k) if k.hash == n.hash => report.unchanged += 1,
            Some(_) => {
                report.updated += 1;
                upserts.push(note_row(n));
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

    let renames = pair_renames(&existing, &gone, &new_notes);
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

    let resolver = Resolver::new(notes);
    let (mut links, mut missing) = (Vec::new(), Vec::new());
    for l in resolver.resolve_all(notes) {
        let row = |to: &str| {
            json!({
                "from": l.from.as_str(),
                "to": to,
                "kind": l.link.kind.as_str(),
                "heading": l.link.heading,
                "alias": l.link.alias,
            })
        };
        match &l.target {
            Target::Note(id) => links.push(row(id.as_str())),
            Target::Missing(name) => missing.push(row(name)),
        }
    }
    let tags: Vec<Value> = notes
        .iter()
        .flat_map(|n| {
            n.tags
                .iter()
                .map(move |t| json!({ "from": n.id.as_str(), "name": t }))
        })
        .collect();
    report.links = links.len();
    report.missing_links = missing.len();
    report.tags = tags.len();

    relate.transaction(
        &[
            // Renames first, so the MERGE below finds the moved node.
            "UNWIND $renames AS r
             MATCH (n:Note {id: r.from})
             SET n.id = r.to, n.former_ids = r.former_ids",
            "MATCH (n:Note) WHERE n.id IN $removed DETACH DELETE n",
            "UNWIND $notes AS r
             MERGE (n:Note {id: r.id})
             SET n.path = r.path, n.title = r.title, n.tags = r.tags,
                 n.aliases = r.aliases, n.body = r.body, n.frontmatter = r.frontmatter,
                 n.hash = r.hash, n.word_count = r.word_count, n.indexed_at = datetime()",
            "MATCH (:Note)-[e:LINKS_TO|TAGGED]->() DELETE e",
            "UNWIND $links AS l
             MATCH (a:Note {id: l.from}) MATCH (b:Note {id: l.to})
             CREATE (a)-[:LINKS_TO {kind: l.kind, heading: l.heading, alias: l.alias}]->(b)",
            "UNWIND $missing AS l
             MATCH (a:Note {id: l.from}) MERGE (m:Missing {name: l.to})
             CREATE (a)-[:LINKS_TO {kind: l.kind, heading: l.heading, alias: l.alias}]->(m)",
            "UNWIND $tags AS t
             MATCH (a:Note {id: t.from}) MERGE (g:Tag {name: t.name})
             CREATE (a)-[:TAGGED]->(g)",
            "MATCH (m:Missing) WHERE NOT EXISTS { (m)<-[:LINKS_TO]-() } DELETE m",
            "MATCH (g:Tag) WHERE NOT EXISTS { (g)<-[:TAGGED]-() } DELETE g",
        ],
        &params! {
            "renames" => rename_rows,
            "removed" => removed,
            "notes" => upserts,
            "links" => links,
            "missing" => missing,
            "tags" => tags,
        },
    )?;
    Ok(report)
}

struct Rename<'a> {
    from: &'a str,
    to: &'a str,
    former_ids: Vec<String>,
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
                ([from], [to]) => {
                    let to = to.id.as_str();
                    // History of every name the note had, oldest first, without
                    // its current one (a note can be renamed back).
                    let mut former_ids = existing[*from].former_ids.clone();
                    former_ids.push((*from).to_owned());
                    let mut seen = HashSet::new();
                    former_ids.retain(|f| f != to && seen.insert(f.clone()));
                    Some(Rename {
                        from,
                        to,
                        former_ids,
                    })
                }
                _ => None,
            },
        )
        .collect();
    renames.sort_by(|a, b| a.from.cmp(b.from));
    renames
}

fn note_row(n: &Note) -> Value {
    json!({
        "id": n.id.as_str(),
        "path": n.path,
        "title": n.title,
        "tags": n.tags,
        "aliases": n.aliases,
        "body": n.body,
        // Nested maps are not valid property values; keep the raw JSON.
        "frontmatter": n.frontmatter.to_string(),
        "hash": n.hash,
        "word_count": n.word_count,
    })
}
