//! The agent's working memory in the harness graph (docs/adr/0013):
//! sessions, entities and observations, under labels `monk index` never
//! writes. Each write is also a line in `.monk/agent/memory.jsonl` (or a
//! session file), which [`restore`] replays into a graph that lost them.
//!
//! ```text
//! (:Session {id, title, model, started_at})
//! (:Entity {key, kind, name})            // key: "<kind>:<name>", lower-cased
//! (:Observation {id, text, at, session, note_ids})
//! (:Note)-[:MENTIONS]->(:Entity)
//! (:Observation)-[:ABOUT]->(:Entity)
//! (:Observation)-[:FROM]->(:Note|:Session)
//! ```

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{GraphError, Relate, params};

/// Where the agent keeps its logs, under the vault root.
pub const AGENT_DIR: &str = ".monk/agent";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityRow {
    pub key: String,
    pub kind: String,
    pub name: String,
}

impl EntityRow {
    /// An entity named `name` of kind `kind` (`person`, `project`, ...),
    /// keyed `<kind>:<name>` lower-cased with runs of spaces collapsed.
    pub fn new(kind: &str, name: &str) -> EntityRow {
        let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let (kind, name) = (norm(kind), norm(name));
        EntityRow {
            key: format!("{}:{}", kind.to_lowercase(), name.to_lowercase()),
            kind,
            name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservationRow {
    pub id: String,
    pub text: String,
    /// Entity keys the observation is about.
    pub about: Vec<String>,
    /// Ids of the notes it came from.
    pub note_ids: Vec<String>,
}

/// One approved `remember`: what it adds to working memory.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryRecord {
    /// ISO-8601 UTC.
    pub at: String,
    pub session: Option<String>,
    pub entities: Vec<EntityRow>,
    /// `(note id, entity key)`: the note mentions the entity.
    pub mentions: Vec<(String, String)>,
    pub observations: Vec<ObservationRow>,
}

/// A session's first line in `.monk/agent/sessions/<id>.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRow {
    pub id: String,
    pub title: String,
    pub model: String,
    pub started_at: String,
}

const WRITE: &[&str] = &[
    "UNWIND $entities AS e MERGE (x:Entity {key: e.key}) SET x.kind = e.kind, x.name = e.name",
    "UNWIND $mentions AS m MATCH (n:Note {id: m[0]}), (e:Entity {key: m[1]}) MERGE (n)-[:MENTIONS]->(e)",
    "UNWIND $observations AS o MERGE (x:Observation {id: o.id}) SET x.text = o.text, x.at = $at, x.session = $session, x.note_ids = o.note_ids",
    "UNWIND $observations AS o UNWIND o.about AS k MATCH (x:Observation {id: o.id}), (e:Entity {key: k}) MERGE (x)-[:ABOUT]->(e)",
    "UNWIND $observations AS o UNWIND o.note_ids AS id MATCH (x:Observation {id: o.id}), (n:Note {id: id}) MERGE (x)-[:FROM]->(n)",
    "UNWIND $observations AS o MATCH (x:Observation {id: o.id}), (s:Session {id: $session}) MERGE (x)-[:FROM]->(s)",
];

/// Write `record` into the graph, in one transaction. Idempotent.
pub fn write(relate: &Relate, record: &MemoryRecord) -> Result<(), GraphError> {
    let p = params! {
        "at" => record.at,
        "session" => record.session,
        "entities" => record.entities,
        "mentions" => record.mentions,
        "observations" => record.observations,
    };
    relate.transaction(WRITE, &p)
}

/// Write `session` into the graph. Idempotent.
pub fn write_session(relate: &Relate, session: &SessionRow) -> Result<(), GraphError> {
    relate.transaction(
        &["MERGE (s:Session {id: $id}) SET s.title = $title, s.model = $model, s.started_at = $started_at"],
        &params! {
            "id" => session.id,
            "title" => session.title,
            "model" => session.model,
            "started_at" => session.started_at,
        },
    )
}

pub fn memory_log(vault_root: &Path) -> PathBuf {
    vault_root.join(AGENT_DIR).join("memory.jsonl")
}

pub fn sessions_dir(vault_root: &Path) -> PathBuf {
    vault_root.join(AGENT_DIR).join("sessions")
}

/// Append one JSON line to `path`, creating it and its folder.
pub fn append_line(path: &Path, value: &impl Serialize) -> Result<(), GraphError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    f.write_all(&line)?;
    Ok(())
}

/// Log `record` (the durable copy), then write it into the graph.
pub fn remember(
    relate: &Relate,
    vault_root: &Path,
    record: &MemoryRecord,
) -> Result<(), GraphError> {
    append_line(&memory_log(vault_root), record)?;
    write(relate, record)
}

/// What [`restore`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Restored {
    pub sessions: usize,
    pub records: usize,
}

/// If the graph holds no working memory but the logs do (the store was
/// deleted or rebuilt), replay them. Lines that do not parse are skipped:
/// the log is append-only and a crash can leave a torn last line.
pub fn restore(relate: &Relate, vault_root: &Path) -> Result<Restored, GraphError> {
    let log = memory_log(vault_root);
    let dir = sessions_dir(vault_root);
    if !log.exists() && !dir.exists() {
        return Ok(Restored::default());
    }
    let rows = relate.query(
        "MATCH (x) WHERE x:Session OR x:Observation OR x:Entity RETURN count(x) AS n",
        &params! {},
    )?;
    if rows
        .first()
        .and_then(|r| r.get("n"))
        .and_then(serde_json::Value::as_u64)
        != Some(0)
    {
        return Ok(Restored::default());
    }
    let mut done = Restored::default();
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for f in files
            .iter()
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        {
            let Ok(file) = fs::File::open(f) else {
                continue;
            };
            let first = BufReader::new(file).lines().next();
            if let Some(Ok(line)) = first
                && let Ok(s) = serde_json::from_str::<SessionRow>(&line)
            {
                write_session(relate, &s)?;
                done.sessions += 1;
            }
        }
    }
    if let Ok(file) = fs::File::open(&log) {
        for line in BufReader::new(file).lines() {
            let Ok(line) = line else { break };
            if let Ok(r) = serde_json::from_str::<MemoryRecord>(&line) {
                write(relate, &r)?;
                done.records += 1;
            }
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_keys_normalize() {
        let e = EntityRow::new("Person", "  Frank   Herbert ");
        assert_eq!(e.key, "person:frank herbert");
        assert_eq!(e.name, "Frank Herbert");
    }
}
