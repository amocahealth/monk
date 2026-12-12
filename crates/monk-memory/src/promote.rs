//! `monk promote`: copy curated notes into long-term memory.
//!
//! The notes a scope selects are staged as rows ([`stage`]) and merged into
//! the memory store ([`MemoryStore`], a Relate store shared by the user's
//! vaults) in one transaction ([`apply`]). Nothing is ever deleted there:
//! a note that has left the vault is marked `archived_at`, and the links a
//! promoted note no longer has are the only thing removed. `monk memory
//! backup` mirrors the store into Neo4j ([`crate::backup`]).
//!
//! ```text
//! (:Note {key: "<vault>:<id>", vault, source_id, path, title, type, tags,
//!         aliases, outline, properties (JSON), updated_at, promoted_at,
//!         [body], [archived_at]})
//! (:Entity {key: "<kind>:<name>" | entity_key, kind, name})
//! (:Tag {name})
//! (:Note)-[:ABOUT]->(:Entity)       // a typed note is about its entity
//! (:Note)-[:MENTIONS]->(:Entity)    // it links to a typed note
//! (:Note)-[:LINKS_TO]->(:Note)      // both ends promoted
//! (:Note)-[:TAGGED]->(:Tag)
//! ```
//!
//! An entity's key does not name the vault, so the same person or book
//! promoted from two vaults is one node that both vaults' notes point to.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use monk_core::{Note, ScopeConfig};
use monk_graph::{Relate, params};
use monk_vault::{Resolver, Target};
use serde_json::{Map, Value, json};

use crate::{MemoryError, MemoryStore};

/// The constraints long-term memory needs, in the memory store and in the
/// Neo4j backup. They are its merge keys, and `relate push`'s.
pub const CONSTRAINTS: &[&str] = &[
    "CREATE CONSTRAINT monk_note_key IF NOT EXISTS FOR (n:Note) REQUIRE n.key IS UNIQUE",
    "CREATE CONSTRAINT monk_entity_key IF NOT EXISTS FOR (e:Entity) REQUIRE e.key IS UNIQUE",
    "CREATE CONSTRAINT monk_tag_name IF NOT EXISTS FOR (t:Tag) REQUIRE t.name IS UNIQUE",
];

/// The ids of the notes `scope` selects: a note matching any of its tags
/// (or a tag nested under one), folders, ids, or the ids its queries
/// returned (`query_ids`). Sorted.
pub fn select(notes: &[Note], scope: &ScopeConfig, query_ids: &BTreeSet<String>) -> Vec<String> {
    let tags: Vec<String> = scope
        .tags
        .iter()
        .map(|t| t.trim().trim_start_matches('#').to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let folders: Vec<String> = scope
        .folders
        .iter()
        .map(|f| {
            let f = f.trim().replace('\\', "/");
            let f = f.trim_matches('/');
            if f.is_empty() || f == "." {
                String::new()
            } else {
                format!("{f}/")
            }
        })
        .collect();
    let ids: BTreeSet<String> = scope
        .ids
        .iter()
        .map(|i| i.trim().trim_end_matches(".md").to_owned())
        .collect();
    let mut out: Vec<String> = notes
        .iter()
        .filter(|n| {
            let id = n.id.as_str();
            ids.contains(id)
                || query_ids.contains(id)
                || folders.iter().any(|f| n.path.starts_with(f.as_str()))
                || n.tags.iter().any(|x| {
                    tags.iter().any(|t| {
                        x == t
                            || x.strip_prefix(t.as_str())
                                .is_some_and(|r| r.starts_with('/'))
                    })
                })
        })
        .map(|n| n.id.as_str().to_owned())
        .collect();
    out.sort();
    out
}

/// What a promotion writes, before it is staged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Staged {
    /// Note rows: key, vault, source id, path, title, tags, properties and timestamps.
    pub notes: Vec<Value>,
    /// `{key, kind, name}` entity rows, one per entity.
    pub entities: Vec<Value>,
    /// Every tag a staged note has.
    pub tags: Vec<String>,
    /// `{from, to}` note keys.
    pub links: Vec<Value>,
    /// `{note, entity}` keys.
    pub abouts: Vec<Value>,
    /// `{note, entity}` keys: a note links to a typed note.
    pub mentions: Vec<Value>,
    /// `{note, tag}`.
    pub tagged: Vec<Value>,
}

impl Staged {
    /// The note keys staged.
    pub fn keys(&self) -> Vec<String> {
        self.notes
            .iter()
            .filter_map(|n| n.get("key").and_then(Value::as_str).map(str::to_owned))
            .collect()
    }
}

/// This vault's name in long-term memory: `[memory] vault`, else the
/// vault folder's name.
pub fn vault_name(root: &std::path::Path, cfg: &monk_core::Config) -> String {
    let name = cfg.memory.vault.trim();
    if !name.is_empty() {
        return name.to_owned();
    }
    root.canonicalize()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "vault".into())
}

/// `<vault>:<note id>`, a promoted note's key in long-term memory.
pub fn note_key(vault: &str, id: &str) -> String {
    format!("{vault}:{id}")
}

/// A typed note's entity: `(key, kind, name)`. The key is the note's
/// `entity_key` property when it has one, else its first identifier in
/// the order `doi`, `arxiv`, `pmid`, `isbn`, `orcid`, `wikidata`, `mesh`
/// (normalised: `doi:10.1038/nature04286`; ADR 0030), else
/// `<type>:<title>`; lower-cased with runs of spaces collapsed, so the
/// same paper, person or concept written in two vaults meets in one node.
pub fn entity_of(note: &Note) -> Option<(String, String, String)> {
    let kind = note.note_type.as_deref()?.trim();
    if kind.is_empty() {
        return None;
    }
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let explicit = note
        .props
        .iter()
        .find(|p| p.key == "entity_key")
        .and_then(|p| p.value.as_str())
        .map(norm)
        .filter(|k| !k.is_empty());
    let ident = || {
        monk_core::ident::IdKind::ALL.iter().find_map(|kind| {
            note.props
                .iter()
                .find(|p| p.key.eq_ignore_ascii_case(kind.as_str()))
                .and_then(|p| match &p.value {
                    serde_json::Value::String(s) => Some(s.clone()),
                    serde_json::Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .and_then(|raw| kind.key(&raw))
        })
    };
    let key = explicit
        .or_else(ident)
        .unwrap_or_else(|| format!("{}:{}", norm(kind), norm(&note.title)));
    Some((key, kind.to_owned(), note.title.clone()))
}

/// Build the rows a promotion writes. `now` is the run's timestamp
/// (`promoted_at`, also every relationship's, so a backup can tell links
/// the notes no longer have from the ones they do).
pub fn stage(notes: &[Note], selected: &[String], vault: &str, bodies: bool, now: &str) -> Staged {
    let by_id: HashMap<&str, &Note> = notes.iter().map(|n| (n.id.as_str(), n)).collect();
    let chosen: BTreeSet<&str> = selected.iter().map(String::as_str).collect();
    let resolver = Resolver::new(notes);
    let mut st = Staged::default();
    let mut entities: BTreeMap<String, Value> = BTreeMap::new();
    let mut tags: BTreeSet<String> = BTreeSet::new();
    let entity = |n: &Note, entities: &mut BTreeMap<String, Value>| {
        entity_of(n).map(|(key, kind, name)| {
            entities
                .entry(key.clone())
                .or_insert_with(|| json!({ "key": key, "kind": kind, "name": name }));
            key
        })
    };
    for id in &chosen {
        let Some(n) = by_id.get(id) else { continue };
        let key = note_key(vault, id);
        let props: Map<String, Value> = n
            .props
            .iter()
            .map(|p| (p.key.clone(), p.value.clone()))
            .collect();
        let updated = n
            .mtime
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
            .unwrap_or_else(|| now.to_owned());
        let mut row = json!({
            "key": key,
            "vault": vault,
            "source_id": id,
            "path": n.path,
            "title": n.title,
            "tags": n.tags,
            "aliases": n.aliases,
            // The outline, as the harness graph's Heading nodes have it
            // (ADR 0034): `## Plot`. Kept even when the body is not.
            "outline": n
                .headings
                .iter()
                .map(|h| format!("{} {}", "#".repeat(h.level), h.text))
                .collect::<Vec<_>>(),
            "properties": Value::String(Value::Object(props).to_string()),
            "updated_at": updated,
            "promoted_at": now,
        });
        if let Some(t) = &n.note_type {
            row["type"] = json!(t);
        }
        if bodies {
            row["body"] = json!(n.body);
        }
        st.notes.push(row);
        if let Some(e) = entity(n, &mut entities) {
            st.abouts
                .push(json!({ "note": key, "entity": e, "at": now }));
        }
        for t in &n.tags {
            tags.insert(t.clone());
            st.tagged.push(json!({ "note": key, "tag": t, "at": now }));
        }
        let mut seen_links = BTreeSet::new();
        let mut seen_mentions = BTreeSet::new();
        for l in &n.links {
            if monk_vault::is_attachment(&l.target) {
                continue;
            }
            let Target::Note(to) = resolver.resolve(&l.target) else {
                continue;
            };
            if to.as_str() == *id {
                continue;
            }
            if chosen.contains(to.as_str()) && seen_links.insert(to.as_str().to_owned()) {
                st.links
                    .push(json!({ "from": key, "to": note_key(vault, to.as_str()), "at": now }));
            }
            if let Some(target) = by_id.get(to.as_str())
                && let Some(e) = entity(target, &mut entities)
                && seen_mentions.insert(e.clone())
            {
                st.mentions
                    .push(json!({ "note": key, "entity": e, "at": now }));
            }
        }
    }
    st.entities = entities.into_values().collect();
    st.tags = tags.into_iter().collect();
    st
}

/// What a promotion will do, or did: computed from the store before it
/// writes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Keys of notes not yet in memory.
    pub new: Vec<String>,
    /// Keys of notes in memory whose stored copy is not newer: rewritten.
    pub updated: Vec<String>,
    /// Keys of notes whose stored copy is strictly newer (`updated_at`):
    /// left as they are.
    pub kept_newer: Vec<String>,
    /// Relationships of the rewritten notes that they no longer have.
    pub dropped: u64,
    /// Ids of this vault's promoted notes that have left it: archived.
    pub archive: Vec<String>,
}

/// The relationship types a promoted note has.
const RELS: &str = "LINKS_TO|ABOUT|MENTIONS|TAGGED";

/// Work out what promoting `staged` into the store behind `relate` would
/// do. `None` is a store that does not exist yet: everything is new.
/// `vault_ids` are every note id the vault has now.
pub fn plan(
    relate: Option<&Relate>,
    staged: &Staged,
    vault: &str,
    vault_ids: &[String],
) -> Result<Plan, MemoryError> {
    let keys = staged.keys();
    let Some(relate) = relate else {
        return Ok(Plan {
            new: keys,
            ..Plan::default()
        });
    };
    let stored: HashMap<String, String> = relate
        .query(
            "MATCH (n:Note) WHERE n.key IN $keys RETURN n.key AS key, n.updated_at AS updated_at",
            &params! { "keys" => keys },
        )?
        .into_iter()
        .filter_map(|r| {
            let key = r.get("key")?.as_str()?.to_owned();
            let at = r
                .get("updated_at")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            Some((key, at))
        })
        .collect();
    let mut plan = Plan::default();
    for row in &staged.notes {
        let key = row["key"].as_str().unwrap_or_default().to_owned();
        let at = row["updated_at"].as_str().unwrap_or_default();
        match stored.get(&key) {
            None => plan.new.push(key),
            Some(old) if old.as_str() > at => plan.kept_newer.push(key),
            Some(_) => plan.updated.push(key),
        }
    }
    let wanted = wanted_rels(staged);
    let had = relate.query(
        &format!(
            "MATCH (n:Note)-[r:{RELS}]->(m) WHERE n.key IN $keys \
             RETURN n.key AS from, type(r) AS type, coalesce(m.key, m.name) AS to"
        ),
        &params! { "keys" => plan.updated },
    )?;
    plan.dropped = had
        .iter()
        .filter(|r| {
            let s = |k: &str| {
                r.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            !wanted.contains(&(s("from"), s("type"), s("to")))
        })
        .count() as u64;
    plan.archive = relate
        .query(
            "MATCH (n:Note {vault: $vault}) WHERE n.archived_at IS NULL AND NOT n.source_id IN $ids \
             RETURN n.source_id AS id ORDER BY id",
            &params! { "vault" => vault, "ids" => vault_ids },
        )?
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    Ok(plan)
}

/// Every `(from, type, to)` relationship `staged` writes.
fn wanted_rels(staged: &Staged) -> BTreeSet<(String, String, String)> {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let mut out = BTreeSet::new();
    for (rows, ty, from, to) in [
        (&staged.links, "LINKS_TO", "from", "to"),
        (&staged.abouts, "ABOUT", "note", "entity"),
        (&staged.mentions, "MENTIONS", "note", "entity"),
        (&staged.tagged, "TAGGED", "note", "tag"),
    ] {
        for r in rows {
            out.insert((s(r, from), ty.to_owned(), s(r, to)));
        }
    }
    out
}

const APPLY: &[&str] = &[
    // Notes are replaced whole (a body no longer promoted goes), unless the
    // stored copy is strictly newer.
    "UNWIND $notes AS r MERGE (n:Note {key: r.key}) \
     WITH n, r WHERE n.updated_at IS NULL OR n.updated_at <= r.updated_at SET n = r",
    // Entities and tags are shared by vaults: they only gain properties.
    "UNWIND $entities AS r MERGE (e:Entity {key: r.key}) SET e += r",
    "UNWIND $tags AS t MERGE (:Tag {name: t})",
    // The rewritten notes' relationships are written afresh.
    "MATCH (n:Note)-[r:LINKS_TO|ABOUT|MENTIONS|TAGGED]->() WHERE n.key IN $keys DELETE r",
    "UNWIND $links AS r MATCH (a:Note {key: r.from}), (b:Note {key: r.to}) CREATE (a)-[:LINKS_TO {promoted_at: r.at}]->(b)",
    "UNWIND $abouts AS r MATCH (a:Note {key: r.note}), (e:Entity {key: r.entity}) CREATE (a)-[:ABOUT {promoted_at: r.at}]->(e)",
    "UNWIND $mentions AS r MATCH (a:Note {key: r.note}), (e:Entity {key: r.entity}) CREATE (a)-[:MENTIONS {promoted_at: r.at}]->(e)",
    "UNWIND $tagged AS r MATCH (a:Note {key: r.note}), (t:Tag {name: r.tag}) CREATE (a)-[:TAGGED {promoted_at: r.at}]->(t)",
    // Promoted again: back from the archive. Gone from the vault: archived,
    // never deleted.
    "MATCH (n:Note) WHERE n.key IN $all AND n.archived_at IS NOT NULL REMOVE n.archived_at",
    "MATCH (n:Note {vault: $vault}) WHERE n.archived_at IS NULL AND NOT n.source_id IN $ids \
     SET n.archived_at = $now",
];

/// Promote `staged` into the memory store, in one transaction: new and
/// older notes are written, notes whose stored copy is newer are kept,
/// the vault's notes that left it (not in `vault_ids`) are archived.
/// Returns what it did.
pub fn apply(
    store: &MemoryStore,
    staged: &Staged,
    vault: &str,
    vault_ids: &[String],
    now: &str,
) -> Result<Plan, MemoryError> {
    let plan = plan(Some(store.relate()), staged, vault, vault_ids)?;
    let kept: BTreeSet<&str> = plan.kept_newer.iter().map(String::as_str).collect();
    let rewritten = |rows: &[Value], from: &str| -> Vec<Value> {
        rows.iter()
            .filter(|r| !kept.contains(r[from].as_str().unwrap_or_default()))
            .cloned()
            .collect()
    };
    let keys: Vec<&String> = plan.new.iter().chain(&plan.updated).collect();
    store.write(
        APPLY,
        &params! {
            "notes" => rewritten(&staged.notes, "key"),
            "entities" => staged.entities,
            "tags" => staged.tags,
            "keys" => keys,
            "links" => rewritten(&staged.links, "from"),
            "abouts" => rewritten(&staged.abouts, "note"),
            "mentions" => rewritten(&staged.mentions, "note"),
            "tagged" => rewritten(&staged.tagged, "note"),
            "all" => staged.keys(),
            "vault" => vault,
            "ids" => vault_ids,
            "now" => now,
        },
    )?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use monk_core::NoteId;

    fn note(id: &str, tags: &[&str], ty: Option<&str>, links: &[&str]) -> Note {
        Note {
            id: NoteId::from(id),
            path: format!("{id}.md"),
            title: id.rsplit('/').next().unwrap().to_owned(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            aliases: vec![],
            links: links
                .iter()
                .map(|t| monk_core::Link {
                    target: t.to_string(),
                    heading: None,
                    alias: None,
                    kind: monk_core::LinkKind::Link,
                    via: None,
                    order: None,
                    block: None,
                    file: None,
                    line: None,
                })
                .collect(),
            frontmatter: Value::Null,
            body: format!("body of {id}"),
            body_line: 1,
            hash: String::new(),
            word_count: 3,
            mtime: Some(1_765_000_000_000),
            note_type: ty.map(str::to_owned),
            props: vec![],
            base_blocks: vec![],
            tasks: vec![],
            blocks: vec![],
            headings: vec![],
            callouts: vec![],
            footnotes: vec![],
            highlights: vec![],
            days: vec![],
        }
    }

    fn notes() -> Vec<Note> {
        let mut graph = note(
            "Concepts/Graph",
            &["concept", "pkm/graph"],
            None,
            &["Jane Doe", "Ideas/Raw", "Nowhere"],
        );
        graph.headings = vec![
            monk_core::Heading {
                level: 1,
                text: "Graph".into(),
                line: 1,
            },
            monk_core::Heading {
                level: 2,
                text: "Uses".into(),
                line: 3,
            },
        ];
        vec![
            graph,
            note("Ideas/Raw", &["draft"], None, &["Graph"]),
            note("People/Jane Doe", &[], Some("Person"), &[]),
        ]
    }

    #[test]
    fn scopes_are_unions() {
        let n = notes();
        let none = BTreeSet::new();
        let by_tag = ScopeConfig {
            tags: vec!["#PKM".into()],
            ..Default::default()
        };
        assert_eq!(select(&n, &by_tag, &none), ["Concepts/Graph"]);
        let mixed = ScopeConfig {
            folders: vec!["/People/".into()],
            ids: vec!["Ideas/Raw.md".into()],
            ..Default::default()
        };
        assert_eq!(select(&n, &mixed, &none), ["Ideas/Raw", "People/Jane Doe"]);
        let root = ScopeConfig {
            folders: vec!["/".into()],
            ..Default::default()
        };
        assert_eq!(select(&n, &root, &none).len(), 3);
        let q: BTreeSet<String> = ["Ideas/Raw".to_owned()].into();
        assert_eq!(select(&n, &ScopeConfig::default(), &q), ["Ideas/Raw"]);
        // `pkm` must not match a tag that only starts with the same letters.
        let partial = ScopeConfig {
            tags: vec!["pk".into()],
            ..Default::default()
        };
        assert!(select(&n, &partial, &none).is_empty());
    }

    #[test]
    fn staging_keeps_provenance_and_entities() {
        let n = notes();
        let st = stage(
            &n,
            &["Concepts/Graph".into(), "People/Jane Doe".into()],
            "work",
            false,
            "2026-12-08T00:00:00Z",
        );
        assert_eq!(st.keys(), ["work:Concepts/Graph", "work:People/Jane Doe"]);
        let g = &st.notes[0];
        assert_eq!(g["vault"], "work");
        assert_eq!(g["source_id"], "Concepts/Graph");
        assert_eq!(g["updated_at"], "2025-12-06T05:46:40Z");
        assert!(g.get("body").is_none(), "bodies are opt-in");
        assert_eq!(g["outline"], json!(["# Graph", "## Uses"]));
        assert_eq!(
            st.entities,
            [json!({"key": "person:jane doe", "kind": "Person", "name": "Jane Doe"})]
        );
        assert_eq!(st.abouts.len(), 1);
        assert_eq!(st.mentions[0]["note"], "work:Concepts/Graph");
        // Ideas/Raw is not promoted, so no LINKS_TO goes to it; Jane is.
        assert_eq!(
            st.links,
            [
                json!({"from": "work:Concepts/Graph", "to": "work:People/Jane Doe", "at": "2026-12-08T00:00:00Z"})
            ]
        );
        assert_eq!(st.tags, ["concept", "pkm/graph"]);
        let with = stage(&n, &["Ideas/Raw".into()], "home", true, "t");
        assert_eq!(with.notes[0]["body"], "body of Ideas/Raw");
        assert!(with.entities.is_empty());
    }

    #[test]
    fn identifiers_key_entities_across_vaults() {
        let mut a = note("Sources/Sleep", &[], Some("Source"), &[]);
        a.props.push(monk_core::Property {
            key: "doi".into(),
            ty: monk_core::PropType::Text,
            source: monk_core::TypeSource::Type,
            value: json!("https://doi.org/10.1038/NATURE04286"),
            valid: true,
            relation: None,
        });
        // Another vault, another title, the same DOI.
        let mut b = note("Papers/Stickgold 2005", &[], Some("Paper"), &[]);
        b.props.push(monk_core::Property {
            key: "DOI".into(),
            ty: monk_core::PropType::Text,
            source: monk_core::TypeSource::Inferred,
            value: json!("10.1038/nature04286"),
            valid: true,
            relation: None,
        });
        assert_eq!(entity_of(&a).unwrap().0, "doi:10.1038/nature04286");
        assert_eq!(entity_of(&a).unwrap().0, entity_of(&b).unwrap().0);
        // A malformed id is not a key: the title is.
        let mut c = note("Concepts/Sleep", &[], Some("Concept"), &[]);
        c.props.push(monk_core::Property {
            key: "wikidata".into(),
            ty: monk_core::PropType::Text,
            source: monk_core::TypeSource::Type,
            value: json!("sleep"),
            valid: true,
            relation: None,
        });
        assert_eq!(entity_of(&c).unwrap().0, "concept:sleep");
    }

    #[test]
    fn entity_key_property_wins() {
        let mut jane = note("People/Jane Doe", &[], Some("Person"), &[]);
        jane.props.push(monk_core::Property {
            key: "entity_key".into(),
            ty: monk_core::PropType::Text,
            source: monk_core::TypeSource::Inferred,
            value: json!("Person:J.  Doe"),
            valid: true,
            relation: None,
        });
        assert_eq!(entity_of(&jane).unwrap().0, "person:j. doe");
    }
}
