//! The memory store: one Relate store, shared by the user's vaults, that
//! holds long-term memory (docs/adr/0029). It lives in the user's data
//! folder (`<data dir>/memory/graph`), not in any vault.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use monk_graph::{GraphError, Relate, Row, params};
use serde_json::Value;

use crate::MemoryError;
use crate::promote::CONSTRAINTS;

/// Search over promoted notes' titles (and bodies, when promoted).
const FULLTEXT: &str =
    "CREATE FULLTEXT INDEX monk_note_text IF NOT EXISTS FOR (n:Note) ON EACH [n.title, n.body]";

/// How often a write is tried when another process holds the store.
const TRIES: u32 = 5;

/// A handle on the memory store.
#[derive(Debug, Clone)]
pub struct MemoryStore {
    relate: Relate,
}

/// What one vault has in long-term memory.
#[derive(Debug, Clone, PartialEq)]
pub struct VaultStatus {
    /// The vault's name in memory.
    pub vault: String,
    /// Notes promoted from it, archived ones included.
    pub notes: u64,
    /// Notes that have since left the vault.
    pub archived: u64,
    /// The latest promotion, an ISO-8601 UTC time.
    pub last_promoted: String,
}

impl MemoryStore {
    /// Open the store at `path` to write, creating it and its schema (the
    /// merge-key constraints and a full-text index) when needed.
    pub fn open(relate_bin: &Path, path: &Path) -> Result<MemoryStore, MemoryError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|source| MemoryError::Io {
                path: dir.to_path_buf(),
                source,
            })?;
        }
        let store = MemoryStore {
            relate: Relate::new(relate_bin, path),
        };
        let mut schema: Vec<&str> = CONSTRAINTS.to_vec();
        schema.push(FULLTEXT);
        store.write(&schema, &params! {})?;
        Ok(store)
    }

    /// A read-only handle on the store at `path`, if there is one. Reads
    /// open a snapshot, so they run beside a promotion; writes fail.
    pub fn reader(relate_bin: &Path, path: &Path, timeout_secs: u64) -> Option<Relate> {
        path.exists().then(|| {
            Relate::new(relate_bin, path)
                .read_only()
                .with_timeout(format!("{timeout_secs}s"))
        })
    }

    /// The store's folder.
    pub fn path(&self) -> &Path {
        self.relate.db_path()
    }

    /// The writable handle.
    pub fn relate(&self) -> &Relate {
        &self.relate
    }

    /// Run `statements` in one transaction, trying again while another
    /// process holds the store.
    pub fn write(
        &self,
        statements: &[&str],
        params: &monk_graph::Params,
    ) -> Result<(), MemoryError> {
        let mut attempt = 1;
        loop {
            match self.relate.transaction(statements, params) {
                Ok(()) => return Ok(()),
                Err(e) if e.is_retryable() && attempt < TRIES => {
                    thread::sleep(Duration::from_millis(250 * u64::from(attempt)));
                    attempt += 1;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// One statement's rows, on this (writable) handle, trying again while
    /// another process holds the store.
    pub fn query(
        &self,
        cypher: &str,
        params: &monk_graph::Params,
    ) -> Result<Vec<Row>, MemoryError> {
        let mut attempt = 1;
        loop {
            match self.relate.query(cypher, params) {
                Ok(rows) => return Ok(rows),
                Err(e) if e.is_retryable() && attempt < TRIES => {
                    thread::sleep(Duration::from_millis(250 * u64::from(attempt)));
                    attempt += 1;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// What each vault has promoted, from a handle on the store (read-only is
/// enough).
pub fn status(relate: &Relate) -> Result<Vec<VaultStatus>, GraphError> {
    let rows = relate.query(
        "MATCH (n:Note) WHERE n.vault IS NOT NULL \
         RETURN n.vault AS vault, count(n) AS notes, count(n.archived_at) AS archived, \
                max(n.promoted_at) AS last_promoted \
         ORDER BY vault",
        &params! {},
    )?;
    let s = |r: &Row, k: &str| {
        r.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let n = |r: &Row, k: &str| r.get(k).and_then(Value::as_u64).unwrap_or(0);
    Ok(rows
        .iter()
        .map(|r| VaultStatus {
            vault: s(r, "vault"),
            notes: n(r, "notes"),
            archived: n(r, "archived"),
            last_promoted: s(r, "last_promoted"),
        })
        .collect())
}

/// `<store>.<suffix>` beside the store: where a restore is pulled, and
/// where the store it replaces is kept.
pub(crate) fn sibling(store: &Path, suffix: &str) -> PathBuf {
    let mut name = store.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(suffix);
    store.with_file_name(name)
}
