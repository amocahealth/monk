//! Project a scanned vault into the harness graph.

use std::collections::{HashMap, HashSet};

use monk_core::Note;
use monk_vault::{Resolver, Target, link_key};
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
    /// New ids of the renames in `renamed` whose content also changed
    /// (matched by similarity, not by hash).
    pub edited_renames: Vec<String>,
    pub links: usize,
    pub missing_links: usize,
    pub tags: usize,
}

/// What the graph already holds about a note.
struct Known {
    hash: String,
    former_ids: Vec<String>,
    aliases: Vec<String>,
}

/// Bodies at least this similar count as the same note edited, when a note
/// vanished and another appeared. Similarity is the share of word 3-grams
/// the two bodies have in common, out of the larger one; 0.5 is git's
/// default for rename detection.
pub const RENAME_SIMILARITY: f64 = 0.5;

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
    sync(relate, notes, false)
}

/// [`sync_vault`], but every edge is rebuilt (`monk index --full`).
pub fn sync_vault_full(relate: &Relate, notes: &[Note]) -> Result<SyncReport, GraphError> {
    sync(relate, notes, true)
}

fn sync(relate: &Relate, notes: &[Note], full: bool) -> Result<SyncReport, GraphError> {
    let existing: HashMap<String, Known> = relate
        .query(
            "MATCH (n:Note) RETURN n.id AS id, n.hash AS hash, n.former_ids AS former_ids,
                    n.aliases AS aliases",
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
                    former_ids,
                    aliases,
                },
            ))
        })
        .collect();

    let mut report = SyncReport::default();
    let mut upserts = Vec::new();
    let mut new_notes = Vec::new();
    // Notes whose edges are rebuilt, and link keys whose resolution may
    // have changed.
    let mut dirty: HashSet<&str> = HashSet::new();
    let mut changed_keys: HashSet<String> = HashSet::new();
    for n in notes {
        match existing.get(n.id.as_str()) {
            Some(k) if k.hash == n.hash => report.unchanged += 1,
            Some(k) => {
                report.updated += 1;
                upserts.push(note_row(n));
                dirty.insert(n.id.as_str());
                let old: HashSet<String> = k.aliases.iter().map(|a| link_key(a)).collect();
                let new: HashSet<String> = n.aliases.iter().map(|a| link_key(a)).collect();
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
    let similar = pair_edited_renames(relate, &existing, &gone, &new_notes, &renames)?;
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
    let old_names = |id: &str| {
        let basename = id.rsplit('/').next().unwrap_or(id);
        let mut keys = vec![link_key(id), link_key(basename)];
        keys.extend(existing[id].aliases.iter().map(|a| link_key(a)));
        keys
    };
    for id in &gone {
        changed_keys.extend(old_names(id));
    }
    for n in &new_notes {
        dirty.insert(n.id.as_str());
        changed_keys.insert(link_key(n.id.as_str()));
        changed_keys.insert(link_key(n.id.basename()));
        changed_keys.extend(n.aliases.iter().map(|a| link_key(a)));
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
        let counted = match &l.target {
            Target::Note(_) => &mut report.links,
            Target::Missing(_) => &mut report.missing_links,
        };
        *counted += 1;
        if !dirty.contains(l.from.as_str()) {
            continue;
        }
        match &l.target {
            Target::Note(id) => links.push(row(id.as_str())),
            Target::Missing(name) => missing.push(row(name)),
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
    let mut dirty: Vec<&str> = dirty.into_iter().collect();
    dirty.sort_unstable();

    if upserts.is_empty() && rename_rows.is_empty() && removed.is_empty() && dirty.is_empty() {
        return Ok(report);
    }
    let mut statements: Vec<&str> = schema::STATEMENTS.to_vec();
    statements.extend_from_slice(&[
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
        "MATCH (a:Note)-[e:LINKS_TO|TAGGED]->() WHERE a.id IN $dirty DELETE e",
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
    if olds.is_empty() || news.is_empty() {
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
            let score = similarity(a, &new_shingles[j]);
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
    if words.len() < 3 {
        return words.into_iter().collect();
    }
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
