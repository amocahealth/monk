//! `monk promote`: copy curated notes into long-term memory.
//!
//! The notes a scope selects are written to a fresh *staging* Relate store
//! in Neo4j's shape, which `relate push` then merges into Neo4j on the
//! staging store's uniqueness constraints. Nothing is ever deleted there:
//! a note that has left the vault is marked `archived_at`, and the links a
//! promoted note no longer has are the only thing removed.
//!
//! ```text
//! (:Note {key: "<vault>:<id>", vault, source_id, path, title, type, tags,
//!         aliases, properties (JSON), updated_at, promoted_at, [body],
//!         [archived_at]})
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
use std::path::Path;
use std::process::Command;

use monk_core::{Note, ScopeConfig};
use monk_graph::{Relate, params};
use monk_vault::{Resolver, Target};
use serde_json::{Map, Value, json};

use crate::{MemoryError, Neo4jEnv, QueryApi};

/// The constraints long-term memory needs, in the staging store and in
/// Neo4j. They are `relate push`'s merge keys.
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

/// `<vault>:<note id>`, a promoted note's key in long-term memory.
pub fn note_key(vault: &str, id: &str) -> String {
    format!("{vault}:{id}")
}

/// A typed note's entity: `(key, kind, name)`. The key is the note's
/// `entity_key` property when it has one, else `<type>:<title>`, both
/// lower-cased with runs of spaces collapsed, so the same thing written in
/// two vaults meets in one node.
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
    let key = explicit.unwrap_or_else(|| format!("{}:{}", norm(kind), norm(&note.title)));
    Some((key, kind.to_owned(), note.title.clone()))
}

/// Build the rows a promotion writes. `now` is the run's timestamp
/// (`promoted_at`, also every relationship's, so links the notes no longer
/// have can be told apart after the push).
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

const STAGE: &[&str] = &[
    "UNWIND $notes AS r CREATE (n:Note) SET n = r",
    "UNWIND $entities AS r CREATE (e:Entity) SET e = r",
    "UNWIND $tags AS t CREATE (:Tag {name: t})",
    "UNWIND $links AS r MATCH (a:Note {key: r.from}), (b:Note {key: r.to}) CREATE (a)-[:LINKS_TO {promoted_at: r.at}]->(b)",
    "UNWIND $abouts AS r MATCH (a:Note {key: r.note}), (e:Entity {key: r.entity}) CREATE (a)-[:ABOUT {promoted_at: r.at}]->(e)",
    "UNWIND $mentions AS r MATCH (a:Note {key: r.note}), (e:Entity {key: r.entity}) CREATE (a)-[:MENTIONS {promoted_at: r.at}]->(e)",
    "UNWIND $tagged AS r MATCH (a:Note {key: r.note}), (t:Tag {name: r.tag}) CREATE (a)-[:TAGGED {promoted_at: r.at}]->(t)",
];

/// Write `staged` into an empty Relate store at `db`.
pub fn write_staging(relate_bin: &Path, db: &Path, staged: &Staged) -> Result<(), MemoryError> {
    let relate = Relate::new(relate_bin, db);
    relate.transaction(CONSTRAINTS, &params! {})?;
    relate.transaction(
        STAGE,
        &params! {
            "notes" => staged.notes,
            "entities" => staged.entities,
            "tags" => staged.tags,
            "links" => staged.links,
            "abouts" => staged.abouts,
            "mentions" => staged.mentions,
            "tagged" => staged.tagged,
        },
    )?;
    Ok(())
}

/// Run `relate push` from the staging store into Neo4j. Notes are replaced
/// whole (a body no longer promoted goes); entities and tags only gain
/// properties, since other vaults share them. Returns relate's JSON report.
pub fn push(
    relate_bin: &Path,
    db: &Path,
    env: &Neo4jEnv,
    dry_run: bool,
) -> Result<Value, MemoryError> {
    let origin = env.query_api_origin()?;
    let relate_bin = &monk_graph::program(relate_bin);
    let mut cmd = Command::new(relate_bin);
    monk_core::process::no_console(&mut cmd)
        .arg("push")
        .arg("--to")
        .arg(&origin)
        .arg("--database")
        .arg(db)
        .args([
            "--updated-at",
            "updated_at",
            "--nodes-update",
            "Note=replace",
            "--json",
        ])
        .env("NEO4J_USERNAME", &env.username)
        .env("NEO4J_PASSWORD", &env.password)
        .env("NEO4J_DATABASE", &env.database)
        .env_remove("NEO4J_URI");
    if dry_run {
        cmd.arg("--dry-run");
    }
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            MemoryError::Graph(monk_graph::GraphError::NotInstalled(
                relate_bin.to_path_buf(),
            ))
        } else {
            MemoryError::Push(e.to_string())
        }
    })?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let report: Option<Value> = stdout
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .and_then(|l| serde_json::from_str(l).ok())
        .or_else(|| serde_json::from_str(&stdout).ok());
    if !out.status.success() {
        let why = report
            .as_ref()
            .and_then(|r| r.get("error"))
            .map(|e| match e.get("message").and_then(Value::as_str) {
                Some(m) => m.to_owned(),
                None => e.to_string(),
            })
            .unwrap_or_else(|| {
                let err = String::from_utf8_lossy(&out.stderr);
                let err = err.trim();
                if err.is_empty() {
                    stdout.trim().to_owned()
                } else {
                    err.to_owned()
                }
            });
        return Err(MemoryError::Push(why));
    }
    Ok(report.unwrap_or(Value::Null))
}

/// What a promotion did.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// `relate push`'s report (its plan, for a dry run).
    pub report: Value,
    /// Relationships of the pushed notes that they no longer have.
    pub dropped: u64,
    /// Notes of this vault that have left it, marked `archived_at` now.
    pub archived: u64,
}

/// Stage `staged` in a scratch store under `<vault>/.monk/`, push it, and
/// (unless `dry_run`) reconcile. `vault_ids` are every note id the vault
/// has now; a promoted note not among them is archived.
#[allow(clippy::too_many_arguments)]
pub fn execute(
    relate_bin: &Path,
    vault_root: &Path,
    env: &Neo4jEnv,
    api: &QueryApi,
    vault: &str,
    staged: &Staged,
    vault_ids: &[String],
    now: &str,
    dry_run: bool,
) -> Result<Outcome, MemoryError> {
    let monk_dir = vault_root.join(monk_core::MONK_DIR);
    let scratch = tempfile::Builder::new()
        .prefix("memory-staging-")
        .tempdir_in(&monk_dir)
        .map_err(|source| MemoryError::Io {
            path: monk_dir.clone(),
            source,
        })?;
    let db = scratch.path().join("store");
    write_staging(relate_bin, &db, staged)?;
    if dry_run {
        let report = push(relate_bin, &db, env, true)?;
        return Ok(Outcome {
            report,
            dropped: 0,
            archived: 0,
        });
    }
    ensure_schema(api)?;
    let report = push(relate_bin, &db, env, false)?;
    let (dropped, archived) = reconcile(api, vault, &staged.keys(), vault_ids, now)?;
    Ok(Outcome {
        report,
        dropped,
        archived,
    })
}

/// Make Neo4j ready for promotions: the constraints `relate push` merges on.
pub fn ensure_schema(api: &QueryApi) -> Result<(), MemoryError> {
    for c in CONSTRAINTS {
        api.run(c, &json!({}), false)?;
    }
    Ok(())
}

/// After a push: drop the relationships of the pushed notes that this run
/// did not write (links removed from the note), mark the vault's notes
/// that left it as archived, and unmark the ones pushed again. Returns
/// `(links dropped, notes archived)`.
pub fn reconcile(
    api: &QueryApi,
    vault: &str,
    pushed: &[String],
    vault_ids: &[String],
    now: &str,
) -> Result<(u64, u64), MemoryError> {
    let count = |rows: crate::Rows| {
        rows.values
            .first()
            .and_then(|r| r.first())
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let dropped = count(api.run(
        "MATCH (n:Note)-[r:LINKS_TO|ABOUT|MENTIONS|TAGGED]->() \
         WHERE n.key IN $keys AND coalesce(r.promoted_at, '') <> $now \
         DELETE r RETURN count(r) AS n",
        &json!({ "keys": pushed, "now": now }),
        false,
    )?);
    api.run(
        "MATCH (n:Note) WHERE n.key IN $keys AND n.archived_at IS NOT NULL REMOVE n.archived_at",
        &json!({ "keys": pushed }),
        false,
    )?;
    let archived = count(api.run(
        "MATCH (n:Note {vault: $vault}) \
         WHERE n.archived_at IS NULL AND NOT n.source_id IN $ids \
         SET n.archived_at = $now RETURN count(n) AS n",
        &json!({ "vault": vault, "ids": vault_ids, "now": now }),
        false,
    )?);
    Ok((dropped, archived))
}

/// `monk memory status`: what long-term memory holds, per vault.
pub fn status(api: &QueryApi) -> Result<crate::Rows, MemoryError> {
    api.run(
        "MATCH (n:Note) WHERE n.vault IS NOT NULL \
         RETURN n.vault AS vault, count(n) AS notes, count(n.archived_at) AS archived, \
                max(n.promoted_at) AS last_promoted \
         ORDER BY vault",
        &json!({}),
        true,
    )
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
            callouts: vec![],
            footnotes: vec![],
            highlights: vec![],
            days: vec![],
        }
    }

    fn notes() -> Vec<Note> {
        vec![
            note(
                "Concepts/Graph",
                &["concept", "pkm/graph"],
                None,
                &["Jane Doe", "Ideas/Raw", "Nowhere"],
            ),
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
    fn entity_key_property_wins() {
        let mut jane = note("People/Jane Doe", &[], Some("Person"), &[]);
        jane.props.push(monk_core::Property {
            key: "entity_key".into(),
            ty: monk_core::PropType::Text,
            source: monk_core::TypeSource::Inferred,
            value: json!("Person:J.  Doe"),
            valid: true,
        });
        assert_eq!(entity_of(&jane).unwrap().0, "person:j. doe");
    }
}
