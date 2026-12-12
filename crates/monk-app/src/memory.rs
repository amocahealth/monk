//! Long-term memory in the app (docs/memory.md, ADR 0029): what the
//! memory store holds, its backups and their schedule, and promoting the
//! open note. The same library calls as `monk promote` and `monk memory`;
//! the desktop only draws what this returns.

use std::path::PathBuf;

use chrono::Utc;
use monk_memory::{MemoryStore, Neo4jEnv, promote, restore, schedule};
use serde::Serialize;

use crate::{App, AppError};

/// The Settings › Memory page.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryView {
    /// The memory store's folder.
    pub store: String,
    /// Whether anything was promoted yet (the store exists).
    pub exists: bool,
    /// This vault's name in memory.
    pub vault: String,
    /// One row per vault: name, notes, archived, last promoted.
    pub vaults: Vec<VaultRow>,
    /// Whether a Neo4j backup is set up (`[neo4j] enabled`).
    pub neo4j: bool,
    /// The backup's server, when one is set up and its env file reads.
    pub neo4j_origin: Option<String>,
    /// Where its password comes from ("the keychain", …), or why it cannot
    /// sign in.
    pub password: Option<String>,
    /// The last backup to Neo4j: time and server.
    pub last_backup: Option<String>,
    /// "every 24 h (as a snapshot), next 2026-12-13 08:00 UTC", or
    /// `None` when scheduled backups are off.
    pub schedule: Option<String>,
    /// Snapshots beside the store, newest first.
    pub snapshots: Vec<String>,
    /// Snapshots kept (`[memory] keep_snapshots`).
    pub keep_snapshots: usize,
}

/// A vault's row on the Memory page.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VaultRow {
    /// Its name in memory.
    pub vault: String,
    /// Notes promoted, archived ones included.
    pub notes: u64,
    /// Notes that have left it.
    pub archived: u64,
    /// The latest promotion.
    pub last_promoted: String,
}

/// What promoting a note would do: the dry run shown before **Promote**.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PromotePreview {
    /// The note's vault path.
    pub path: String,
    /// Its key in memory, `<vault>:<note id>`.
    pub key: String,
    /// "new", "updated" or "kept" (the stored copy is newer).
    pub outcome: &'static str,
    /// Whether the body goes too (`[memory] bodies`).
    pub bodies: bool,
    /// Entities, tags and links staged with it.
    pub entities: usize,
    /// Tags staged.
    pub tags: usize,
    /// Links staged.
    pub links: usize,
}

impl App {
    fn memory_store(&self) -> PathBuf {
        self.config.memory_store_path()
    }

    /// The Memory page: the store, its vaults, the backup and schedule.
    pub fn memory_view(&self) -> MemoryView {
        let cfg = &self.config;
        let store = self.memory_store();
        let vaults = MemoryStore::reader(&cfg.graph.relate_bin, &store, cfg.memory.timeout_secs)
            .and_then(|ro| monk_memory::status(&ro).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|r| VaultRow {
                vault: r.vault,
                notes: r.notes,
                archived: r.archived,
                last_promoted: r.last_promoted,
            })
            .collect();
        let (neo4j_origin, password) = if cfg.neo4j.enabled {
            match Neo4jEnv::load(&cfg.neo4j_env_path(&self.root)) {
                Ok(env) => (
                    env.query_api_origin().ok(),
                    Some(format!("password from {}", env.password_from.label())),
                ),
                Err(e) => (None, Some(e.to_string())),
            }
        } else {
            (None, None)
        };
        let last_backup = monk_memory::backup::last(&store).map(|b| {
            format!(
                "{} to {}",
                b["at"].as_str().unwrap_or("?"),
                b["origin"].as_str().unwrap_or("?")
            )
        });
        let every = cfg.memory.backup_every_hours;
        let schedule = schedule::next(&store, every).map(|at| {
            format!(
                "every {every} h ({}), next {}",
                if cfg.neo4j.enabled {
                    "to Neo4j"
                } else {
                    "as a snapshot"
                },
                at.format("%Y-%m-%d %H:%M UTC")
            )
        });
        MemoryView {
            store: store.display().to_string(),
            exists: store.exists(),
            vault: promote::vault_name(&self.root, cfg),
            vaults,
            neo4j: cfg.neo4j.enabled,
            neo4j_origin,
            password,
            last_backup,
            schedule,
            snapshots: schedule::snapshots(&schedule::snapshots_dir(&store))
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
            keep_snapshots: cfg.memory.keep_snapshots,
        }
    }

    /// What promoting the note at `path` would do; nothing is written.
    pub fn plan_promote(&self, path: &str) -> Result<PromotePreview, AppError> {
        let (staged, key, bodies) = self.stage_one(path)?;
        let cfg = &self.config;
        let ro = MemoryStore::reader(
            &cfg.graph.relate_bin,
            &self.memory_store(),
            cfg.memory.timeout_secs,
        );
        let plan = promote::plan(ro.as_ref(), &staged, &self.memory_name(), &self.note_ids())?;
        Ok(PromotePreview {
            path: path.to_owned(),
            outcome: outcome(&plan, &key),
            key,
            bodies,
            entities: staged.entities.len(),
            tags: staged.tags.len(),
            links: staged.links.len(),
        })
    }

    /// Promote the note at `path` into long-term memory, in one
    /// transaction. Returns what was done, for a toast.
    pub fn promote(&self, path: &str) -> Result<String, AppError> {
        let (staged, key, _) = self.stage_one(path)?;
        let cfg = &self.config;
        let store = MemoryStore::open(&cfg.graph.relate_bin, &self.memory_store())?;
        let plan = promote::apply(
            &store,
            &staged,
            &self.memory_name(),
            &self.note_ids(),
            &now(),
        )?;
        Ok(match outcome(&plan, &key) {
            "kept" => format!("{key} kept: the copy in memory is newer"),
            o => format!("{key} promoted ({o})"),
        })
    }

    /// Whether the note at `path` is in long-term memory.
    pub fn is_promoted(&self, path: &str) -> bool {
        let cfg = &self.config;
        let Some(note) = self.notes().iter().find(|n| n.path == path).cloned() else {
            return false;
        };
        let Some(ro) = MemoryStore::reader(&cfg.graph.relate_bin, &self.memory_store(), 5) else {
            return false;
        };
        let key = promote::note_key(&self.memory_name(), note.id.as_str());
        ro.query(
            "MATCH (n:Note {key: $k}) WHERE n.archived_at IS NULL RETURN 1 AS one",
            &monk_graph::params! { "k" => key },
        )
        .is_ok_and(|rows| !rows.is_empty())
    }

    /// A snapshot of the memory store now, pruned to `keep_snapshots`.
    pub fn memory_snapshot(&self) -> Result<String, AppError> {
        let store = self.memory_store();
        if !store.exists() {
            return Err(AppError::Invalid(
                "long-term memory is empty: promote a note first".into(),
            ));
        }
        let dir = schedule::snapshots_dir(&store);
        let stamp = schedule::stamp(Utc::now());
        let file = restore::snapshot(&self.config.graph.relate_bin, &store, &dir, &stamp)?;
        let pruned = schedule::prune(&dir, self.config.memory.keep_snapshots)?.len();
        Ok(schedule::Ran::Snapshot { file, pruned }.to_string())
    }

    /// Back up now: to Neo4j when a backup is set up, else a snapshot.
    /// Slow (a `relate push`): call it off the UI thread.
    pub fn memory_backup_now(&self) -> Result<String, AppError> {
        let store = self.memory_store();
        if !store.exists() {
            return Err(AppError::Invalid(
                "long-term memory is empty: promote a note first".into(),
            ));
        }
        Ok(schedule::run(&self.root, &self.config, &store, Utc::now())?.to_string())
    }

    /// Run a scheduled backup if one is due (`[memory]
    /// backup_every_hours`); `None` if not. Slow: off the UI thread.
    pub fn memory_backup_if_due(&self) -> Result<Option<String>, AppError> {
        Ok(
            schedule::run_due(&self.root, &self.config, &self.memory_store())?
                .map(|r| r.to_string()),
        )
    }

    fn memory_name(&self) -> String {
        promote::vault_name(&self.root, &self.config)
    }

    fn note_ids(&self) -> Vec<String> {
        self.notes()
            .iter()
            .map(|n| n.id.as_str().to_owned())
            .collect()
    }

    /// The note at `path` staged for promotion: rows, its key, and
    /// whether its body goes.
    fn stage_one(&self, path: &str) -> Result<(promote::Staged, String, bool), AppError> {
        if self.is_project() {
            return Err(AppError::Invalid(
                "a project has no long-term memory".into(),
            ));
        }
        let notes = self.notes().clone();
        let note = notes
            .iter()
            .find(|n| n.path == path)
            .ok_or_else(|| AppError::Invalid(format!("no note at {path}")))?;
        let id = note.id.as_str().to_owned();
        let name = self.memory_name();
        let bodies = self.config.memory.bodies;
        let staged = promote::stage(&notes, std::slice::from_ref(&id), &name, bodies, &now());
        Ok((staged, promote::note_key(&name, &id), bodies))
    }
}

fn outcome(plan: &promote::Plan, key: &str) -> &'static str {
    if plan.new.iter().any(|k| k == key) {
        "new"
    } else if plan.kept_newer.iter().any(|k| k == key) {
        "kept"
    } else {
        "updated"
    }
}

fn now() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}
