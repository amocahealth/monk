//! Scheduled backups of long-term memory, and snapshot retention.
//!
//! The memory store is curated and cannot be rebuilt from any vault, so
//! `[memory] backup_every_hours` backs it up without anyone remembering
//! to: to Neo4j when a backup is set up (`[neo4j] enabled`), else as a
//! snapshot beside the store. `monk watch` and the app call [`run_due`] on
//! their timers; one process at a time does the work.

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};
use monk_core::Config;
use serde_json::{Value, json};

use crate::store::sibling;
use crate::{MemoryError, Neo4jEnv, QueryApi, backup, restore};

/// What a scheduled run did.
#[derive(Debug, Clone, PartialEq)]
pub enum Ran {
    /// Pushed to the Neo4j backup at this origin.
    Backup {
        /// The Query API's origin.
        origin: String,
    },
    /// Took a snapshot; older ones beyond `keep_snapshots` were removed.
    Snapshot {
        /// The new snapshot.
        file: PathBuf,
        /// Snapshots removed.
        pruned: usize,
    },
}

impl std::fmt::Display for Ran {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ran::Backup { origin } => write!(f, "backed up long-term memory to {origin}"),
            Ran::Snapshot { file, pruned } => {
                write!(f, "snapshot of long-term memory: {}", file.display())?;
                if *pruned > 0 {
                    write!(f, " ({pruned} older removed)")?;
                }
                Ok(())
            }
        }
    }
}

/// A snapshot's name: the UTC time to the millisecond, `20261212T080000123Z`,
/// so names sort by age and two snapshots in one second do not collide.
pub fn stamp(at: DateTime<Utc>) -> String {
    at.format("%Y%m%dT%H%M%S%3fZ").to_string()
}

/// Whether a run is due: never with `every_hours` 0; at once with no run
/// yet; else once `every_hours` have passed since `last`.
pub fn due(last: Option<DateTime<Utc>>, every_hours: u64, now: DateTime<Utc>) -> bool {
    if every_hours == 0 {
        return false;
    }
    match last {
        None => true,
        Some(last) => now - last >= chrono::Duration::hours(every_hours as i64),
    }
}

/// When the next run is due, for the app and `monk memory status`: `None`
/// when scheduling is off.
pub fn next(store: &Path, every_hours: u64) -> Option<DateTime<Utc>> {
    if every_hours == 0 {
        return None;
    }
    Some(match last_run(store) {
        Some(at) => at + chrono::Duration::hours(every_hours as i64),
        None => Utc::now(),
    })
}

/// Where scheduled runs are recorded: `schedule.json` beside the store.
pub fn record_path(store: &Path) -> PathBuf {
    sibling(store, "schedule.json")
}

/// The last scheduled run's time, if any.
pub fn last_run(store: &Path) -> Option<DateTime<Utc>> {
    let text = std::fs::read_to_string(record_path(store)).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    DateTime::parse_from_rfc3339(v["at"].as_str()?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// The snapshots folder: `snapshots/` beside the store.
pub fn snapshots_dir(store: &Path) -> PathBuf {
    store
        .parent()
        .map(|p| p.join("snapshots"))
        .unwrap_or_else(|| PathBuf::from("snapshots"))
}

/// The snapshots in `dir`, newest first (their names are UTC stamps).
pub fn snapshots(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut all: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "rl"))
        .collect();
    all.sort();
    all.reverse();
    all
}

/// Keep the newest `keep` snapshots in `dir` and remove the rest; `keep`
/// 0 keeps them all. Returns what was removed.
///
/// Snapshots are Monk's own copies of the memory store, not vault files,
/// so they are removed outright (the vault's `.trash/` rule is for notes).
pub fn prune(dir: &Path, keep: usize) -> Result<Vec<PathBuf>, MemoryError> {
    if keep == 0 {
        return Ok(Vec::new());
    }
    let old: Vec<PathBuf> = snapshots(dir).into_iter().skip(keep).collect();
    for p in &old {
        let gone = if p.is_dir() {
            std::fs::remove_dir_all(p)
        } else {
            std::fs::remove_file(p)
        };
        gone.map_err(|source| MemoryError::Io {
            path: p.clone(),
            source,
        })?;
    }
    Ok(old)
}

/// The Neo4j backup's env and a Query API client. Refuses when no backup
/// is set up, and a server Monk must not reach (plaintext off this
/// machine, or remote when `[memory] allow_remote` is off).
pub fn connect(
    root: &Path,
    cfg: &Config,
    timeout: Duration,
) -> Result<(Neo4jEnv, QueryApi), MemoryError> {
    if !cfg.neo4j.enabled {
        return Err(MemoryError::Refused(format!(
            "no Neo4j backup is set up: set [neo4j] enabled = true and put the server in {} (see docs/memory.md)",
            cfg.neo4j_env_path(root).display()
        )));
    }
    let env = Neo4jEnv::load(&cfg.neo4j_env_path(root))?;
    env.check_transport(cfg.memory.allow_remote)?;
    let api = QueryApi::new(&env, timeout)?;
    Ok((env, api))
}

/// Run a scheduled backup if one is due for `store`: `None` when
/// scheduling is off, nothing is promoted yet, it is not due, or another
/// process is running one now.
pub fn run_due(root: &Path, cfg: &Config, store: &Path) -> Result<Option<Ran>, MemoryError> {
    let now = Utc::now();
    if !store.exists() || !due(last_run(store), cfg.memory.backup_every_hours, now) {
        return Ok(None);
    }
    let Some(_lock) = Lock::take(store) else {
        return Ok(None);
    };
    let ran = run(root, cfg, store, now)?;
    let at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let kind = match &ran {
        Ran::Backup { .. } => "neo4j",
        Ran::Snapshot { .. } => "snapshot",
    };
    let path = record_path(store);
    std::fs::write(&path, json!({ "at": at, "kind": kind }).to_string())
        .map_err(|source| MemoryError::Io { path, source })?;
    Ok(Some(ran))
}

/// Back up now: to Neo4j if a backup is set up, else a snapshot (pruned
/// to `keep_snapshots`).
pub fn run(
    root: &Path,
    cfg: &Config,
    store: &Path,
    now: DateTime<Utc>,
) -> Result<Ran, MemoryError> {
    let bin = &cfg.graph.relate_bin;
    if cfg.neo4j.enabled {
        let (env, api) = connect(root, cfg, Duration::from_secs(cfg.memory.timeout_secs))?;
        let origin = env.query_api_origin()?;
        backup::backup(bin, store, &env, &api, false)?;
        let at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        backup::record(store, &origin, &env.database, &at)?;
        return Ok(Ran::Backup { origin });
    }
    let dir = snapshots_dir(store);
    let stamp = stamp(now);
    let file = restore::snapshot(bin, store, &dir, &stamp)?;
    let pruned = prune(&dir, cfg.memory.keep_snapshots)?.len();
    Ok(Ran::Snapshot { file, pruned })
}

/// `schedule.lock` beside the store while a scheduled run works, so two
/// processes (the app and `monk watch`) do not back up at once. A lock
/// older than a day is taken to be left by a crash.
struct Lock(PathBuf);

impl Lock {
    fn take(store: &Path) -> Option<Lock> {
        let path = sibling(store, "schedule.lock");
        let stale = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 3600));
        if stale {
            // Monk's own lock file, not a vault file.
            let _ = std::fs::remove_file(&path);
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .ok()
            .map(|_| Lock(path))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Monk's own lock file, not a vault file.
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn due_by_the_hours_since_the_last_run() {
        let now = at("2026-12-12T12:00:00Z");
        let cases = [
            (None, 0, false),
            (None, 24, true),
            (Some("2026-12-12T11:00:00Z"), 24, false),
            (Some("2026-12-11T12:00:00Z"), 24, true),
            (Some("2026-12-12T11:00:00Z"), 1, true),
            (Some("2026-12-12T11:30:00Z"), 1, false),
            (Some("2026-12-01T00:00:00Z"), 0, false),
        ];
        for (last, every, want) in cases {
            assert_eq!(
                due(last.map(at), every, now),
                want,
                "{last:?} every {every}"
            );
        }
    }

    #[test]
    fn retention_keeps_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        for stamp in [
            "20261210T000000Z",
            "20261212T000000Z",
            "20261211T000000Z",
            "20261209T000000Z",
        ] {
            std::fs::write(dir.path().join(format!("{stamp}.rl")), "x").unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), "kept").unwrap();
        assert!(prune(dir.path(), 0).unwrap().is_empty());
        let gone = prune(dir.path(), 2).unwrap();
        let name = |p: &PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            gone.iter().map(name).collect::<Vec<_>>(),
            ["20261210T000000Z.rl", "20261209T000000Z.rl"]
        );
        assert_eq!(
            snapshots(dir.path()).iter().map(name).collect::<Vec<_>>(),
            ["20261212T000000Z.rl", "20261211T000000Z.rl"]
        );
        assert!(dir.path().join("notes.txt").exists());
    }

    #[test]
    fn one_run_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("graph");
        let first = Lock::take(&store).unwrap();
        assert!(Lock::take(&store).is_none());
        drop(first);
        assert!(Lock::take(&store).is_some());
    }

    #[test]
    fn the_next_run_follows_the_record() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("graph");
        assert_eq!(next(&store, 0), None);
        std::fs::write(record_path(&store), r#"{"at":"2026-12-12T08:00:00Z"}"#).unwrap();
        assert_eq!(last_run(&store), Some(at("2026-12-12T08:00:00Z")));
        assert_eq!(next(&store, 6), Some(at("2026-12-12T14:00:00Z")));
    }
}
