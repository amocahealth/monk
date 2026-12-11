//! `monk memory backup`: mirror the memory store into Neo4j with `relate
//! push` (docs/adr/0029). Neo4j is a backup, usually on another machine,
//! and never needed for anything else. Nothing is deleted there but the
//! relationships the pushed notes no longer have.

use std::path::{Path, PathBuf};
use std::process::Command;

use monk_graph::{Relate, params};
use serde_json::{Value, json};

use crate::promote::CONSTRAINTS;
use crate::{MemoryError, Neo4jEnv, QueryApi};

/// What a backup did.
#[derive(Debug, Clone, PartialEq)]
pub struct Backup {
    /// `relate push`'s report (its plan, for a dry run).
    pub report: Value,
    /// Relationships in Neo4j that the pushed notes no longer have, removed.
    pub dropped: u64,
}

/// Make Neo4j ready: the constraints `relate push` merges on.
pub fn ensure_schema(api: &QueryApi) -> Result<(), MemoryError> {
    for c in CONSTRAINTS {
        api.run(c, &json!({}), false)?;
    }
    Ok(())
}

/// Push the store at `store` into the Neo4j `env` names. A dry run asks
/// `relate push` for its plan and writes nothing. Notes are replaced whole
/// (newer wins on `updated_at`); entities and tags only gain properties.
pub fn backup(
    relate_bin: &Path,
    store: &Path,
    env: &Neo4jEnv,
    api: &QueryApi,
    dry_run: bool,
) -> Result<Backup, MemoryError> {
    if dry_run {
        let report = push(relate_bin, store, env, true)?;
        return Ok(Backup { report, dropped: 0 });
    }
    ensure_schema(api)?;
    let report = push(relate_bin, store, env, false)?;
    let dropped = drop_stale(relate_bin, store, api)?;
    Ok(Backup { report, dropped })
}

/// Remove the relationships in Neo4j that a pushed note no longer has. A
/// promotion stamps a note and its relationships with one `promoted_at`;
/// in Neo4j, a relationship of a note the push replaced (its `promoted_at`
/// is the local one) that carries another stamp is stale.
fn drop_stale(relate_bin: &Path, store: &Path, api: &QueryApi) -> Result<u64, MemoryError> {
    let notes: Vec<Value> = Relate::new(relate_bin, store)
        .read_only()
        .query(
            "MATCH (n:Note) WHERE n.promoted_at IS NOT NULL RETURN n.key AS key, n.promoted_at AS at",
            &params! {},
        )?
        .into_iter()
        .map(Value::Object)
        .collect();
    let rows = api.run(
        "UNWIND $notes AS x \
         MATCH (n:Note {key: x.key})-[r:LINKS_TO|ABOUT|MENTIONS|TAGGED]->() \
         WHERE n.promoted_at = x.at AND coalesce(r.promoted_at, '') <> x.at \
         DELETE r RETURN count(r) AS n",
        &json!({ "notes": notes }),
        false,
    )?;
    Ok(rows
        .values
        .first()
        .and_then(|r| r.first())
        .and_then(Value::as_u64)
        .unwrap_or(0))
}

/// Run `relate push` from `db` into Neo4j. Returns relate's JSON report.
pub fn push(
    relate_bin: &Path,
    db: &Path,
    env: &Neo4jEnv,
    dry_run: bool,
) -> Result<Value, MemoryError> {
    let origin = env.query_api_origin()?;
    let mut cmd = command(relate_bin, env);
    cmd.arg("push")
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
        ]);
    if dry_run {
        cmd.arg("--dry-run");
    }
    let stdout = run(relate_bin, &mut cmd, "push")?;
    Ok(json_report(&stdout).unwrap_or(Value::Null))
}

/// A `relate` command with Neo4j's credentials in its environment (never
/// on its command line).
pub(crate) fn command(relate_bin: &Path, env: &Neo4jEnv) -> Command {
    let mut cmd = Command::new(monk_graph::program(relate_bin));
    monk_core::process::no_console(&mut cmd)
        .env("NEO4J_USERNAME", &env.username)
        .env("NEO4J_PASSWORD", &env.password)
        .env("NEO4J_DATABASE", &env.database)
        .env_remove("NEO4J_URI")
        .env_remove("NEO4J_HTTP_URI");
    cmd
}

/// Run a `relate` subcommand; its stdout, or why it failed.
pub(crate) fn run(
    relate_bin: &Path,
    cmd: &mut Command,
    what: &'static str,
) -> Result<String, MemoryError> {
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            MemoryError::Graph(monk_graph::GraphError::NotInstalled(monk_graph::program(
                relate_bin,
            )))
        } else {
            MemoryError::Relate {
                command: what,
                message: e.to_string(),
            }
        }
    })?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(stdout);
    }
    let why = json_report(&stdout)
        .as_ref()
        .and_then(|r| r.get("error"))
        .map(|e| match e.get("message").and_then(Value::as_str) {
            Some(m) => m.to_owned(),
            None => e.to_string(),
        })
        .unwrap_or_else(|| {
            let err = String::from_utf8_lossy(&out.stderr);
            // relate adds a hint about its feedback channel; not ours to show.
            let err: Vec<&str> = err
                .lines()
                .filter(|l| !l.starts_with("hint: agent feedback"))
                .collect();
            let err = err.join("\n");
            if err.trim().is_empty() {
                stdout.trim().to_owned()
            } else {
                err.trim().to_owned()
            }
        });
    Err(MemoryError::Relate {
        command: what,
        message: why,
    })
}

/// The last JSON object `relate` printed, if any.
fn json_report(stdout: &str) -> Option<Value> {
    stdout
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .and_then(|l| serde_json::from_str(l).ok())
        .or_else(|| serde_json::from_str(stdout).ok())
}

/// Where the last backup is recorded: `backup.json` beside the store.
pub fn record_path(store: &Path) -> PathBuf {
    crate::store::sibling(store, "backup.json")
}

/// Note a finished backup: when, and to which server.
pub fn record(store: &Path, origin: &str, database: &str, at: &str) -> Result<(), MemoryError> {
    let path = record_path(store);
    let text = json!({ "at": at, "origin": origin, "database": database }).to_string();
    std::fs::write(&path, text).map_err(|source| MemoryError::Io { path, source })
}

/// The last backup's record (`at`, `origin`, `database`), if there was one.
pub fn last(store: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(record_path(store)).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_the_last_json_line() {
        assert_eq!(
            json_report("plan\n{\"a\":1}\n{\"b\":2}\n"),
            Some(json!({"b": 2}))
        );
        assert_eq!(json_report("no json"), None);
    }

    #[test]
    fn records_sit_beside_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("graph");
        assert_eq!(last(&store), None);
        record(
            &store,
            "https://db.example.org:7473",
            "neo4j",
            "2026-12-12T00:00:00Z",
        )
        .unwrap();
        assert_eq!(record_path(&store), dir.path().join("graph.backup.json"));
        assert_eq!(last(&store).unwrap()["at"], "2026-12-12T00:00:00Z");
    }
}
