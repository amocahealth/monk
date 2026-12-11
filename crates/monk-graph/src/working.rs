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

/// A person, project or other thing the agent remembers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityRow {
    /// `<kind>:<name>`, lower-cased: the merge key.
    pub key: String,
    /// `person`, `project`, ...
    pub kind: String,
    /// The name as given, spaces collapsed.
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

/// Something the agent noted about one or more entities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservationRow {
    /// Unique id: the merge key.
    pub id: String,
    /// What was observed.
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
    /// The session it was approved in, if any.
    pub session: Option<String>,
    /// Entities to create or update.
    pub entities: Vec<EntityRow>,
    /// `(note id, entity key)`: the note mentions the entity.
    pub mentions: Vec<(String, String)>,
    /// Observations to add.
    pub observations: Vec<ObservationRow>,
}

/// A session's first line in `.monk/agent/sessions/<id>.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRow {
    /// The session id, also its file name.
    pub id: String,
    /// What the session is about.
    pub title: String,
    /// The model the agent used.
    pub model: String,
    /// ISO-8601 UTC.
    pub started_at: String,
}

const WRITE: &[&str] = &[
    "UNWIND $entities AS e MERGE (x:Entity {key: e.key}) SET x.kind = e.kind, x.name = e.name",
    "UNWIND $mentions AS m MATCH (n:Note {id: m[0]}), (e:Entity {key: m[1]}) MERGE (n)-[:MENTIONS]->(e)",
    "UNWIND $observations AS o MERGE (x:Observation {id: o.id}) SET x.text = o.text, x.at = o.at, x.session = o.session, x.note_ids = o.note_ids",
    "UNWIND $observations AS o UNWIND o.about AS k MATCH (x:Observation {id: o.id}), (e:Entity {key: k}) MERGE (x)-[:ABOUT]->(e)",
    "UNWIND $observations AS o UNWIND o.note_ids AS id MATCH (x:Observation {id: o.id}), (n:Note {id: id}) MERGE (x)-[:FROM]->(n)",
    "UNWIND $observations AS o MATCH (x:Observation {id: o.id}), (s:Session {id: o.session}) MERGE (x)-[:FROM]->(s)",
];

/// Write `records` into the graph, in one transaction. Idempotent.
pub fn write_all(relate: &Relate, records: &[MemoryRecord]) -> Result<(), GraphError> {
    let mut observations = Vec::new();
    for r in records {
        for o in &r.observations {
            let mut v = serde_json::to_value(o)?;
            v["at"] = serde_json::json!(r.at);
            v["session"] = serde_json::json!(r.session);
            observations.push(v);
        }
    }
    let p = params! {
        "entities" => records.iter().flat_map(|r| &r.entities).collect::<Vec<_>>(),
        "mentions" => records.iter().flat_map(|r| &r.mentions).collect::<Vec<_>>(),
        "observations" => observations,
    };
    relate.transaction(WRITE, &p)
}

/// Write `record` into the graph, in one transaction. Idempotent.
pub fn write(relate: &Relate, record: &MemoryRecord) -> Result<(), GraphError> {
    write_all(relate, std::slice::from_ref(record))
}

/// Write `sessions` into the graph, in one transaction. Idempotent.
pub fn write_sessions(relate: &Relate, sessions: &[SessionRow]) -> Result<(), GraphError> {
    relate.transaction(
        &["UNWIND $sessions AS r MERGE (s:Session {id: r.id}) SET s.title = r.title, s.model = r.model, s.started_at = r.started_at"],
        &params! { "sessions" => sessions },
    )
}

/// Write `session` into the graph. Idempotent.
pub fn write_session(relate: &Relate, session: &SessionRow) -> Result<(), GraphError> {
    write_sessions(relate, std::slice::from_ref(session))
}

/// `.monk/agent/memory.jsonl`: every approved `remember`, one per line.
pub fn memory_log(vault_root: &Path) -> PathBuf {
    vault_root.join(AGENT_DIR).join("memory.jsonl")
}

/// `.monk/agent/sessions/`: one transcript file per session.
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
        .read(true)
        .open(path)?;
    let mut line = Vec::new();
    // A crash can leave a torn last line; start on a line of our own.
    let len = f.metadata()?.len();
    if len > 0 {
        use std::io::{Read, Seek, SeekFrom};
        let mut last = [0u8];
        f.seek(SeekFrom::Start(len - 1))?;
        f.read_exact(&mut last)?;
        if last[0] != b'\n' {
            line.push(b'\n');
        }
    }
    line.extend(serde_json::to_vec(value)?);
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
    /// Sessions written back.
    pub sessions: usize,
    /// Memory records written back.
    pub records: usize,
}

/// Replay the logs into a graph that lacks what they hold (the store was
/// deleted or rebuilt): sessions when any logged one is missing, memory
/// records when it has no entity or observation. Each part is one
/// transaction, so a replay is all or nothing; every write is a MERGE, so
/// replaying twice changes nothing. Lines that do not parse are skipped:
/// a crash can leave a torn line.
pub fn restore(relate: &Relate, vault_root: &Path) -> Result<Restored, GraphError> {
    let log = memory_log(vault_root);
    let dir = sessions_dir(vault_root);
    if !log.exists() && !dir.exists() {
        return Ok(Restored::default());
    }
    let count = |q: &str| -> Result<u64, GraphError> {
        Ok(relate
            .query(q, &params! {})?
            .first()
            .and_then(|r| r.get("n"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0))
    };
    let mut done = Restored::default();
    let mut sessions = Vec::new();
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
            if let Some(Ok(line)) = BufReader::new(file).lines().next()
                && let Ok(s) = serde_json::from_str::<SessionRow>(&line)
            {
                sessions.push(s);
            }
        }
    }
    let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
    let missing = if ids.is_empty() {
        0
    } else {
        relate
            .query(
                "UNWIND $ids AS id OPTIONAL MATCH (s:Session {id: id}) WITH id, s WHERE s IS NULL RETURN count(id) AS n",
                &params! { "ids" => ids },
            )?
            .first()
            .and_then(|r| r.get("n"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
    };
    if missing > 0 {
        write_sessions(relate, &sessions)?;
        done.sessions = sessions.len();
    }
    if log.exists() && count("MATCH (x) WHERE x:Observation OR x:Entity RETURN count(x) AS n")? == 0
    {
        let records: Vec<MemoryRecord> = BufReader::new(fs::File::open(&log)?)
            .lines()
            .map_while(Result::ok)
            .filter_map(|l| serde_json::from_str(&l).ok())
            .collect();
        if !records.is_empty() {
            write_all(relate, &records)?;
            done.records = records.len();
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

    #[test]
    fn a_torn_line_does_not_swallow_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/log.jsonl");
        append_line(&p, &serde_json::json!({"n": 1})).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"{\"n\": 2")
            .unwrap();
        append_line(&p, &serde_json::json!({"n": 3})).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines, ["{\"n\":1}", "{\"n\": 2", "{\"n\":3}"]);
    }
}
