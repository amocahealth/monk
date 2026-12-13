//! `monk memory restore` and `monk memory snapshot` (docs/adr/0029).
//!
//! A restore pulls long-term memory from the Neo4j backup with `relate pull`
//! into a new store beside the current one; only [`swap`] puts it in place,
//! and the store it replaces is kept, never deleted. A snapshot is a
//! `relate clone` of the store into a single `.rl` file.

use std::path::{Path, PathBuf};

use monk_graph::{Relate, params};
use serde_json::Value;

use crate::backup::{command, run};
use crate::store::sibling;
use crate::{MemoryError, MemoryStore, Neo4jEnv};

/// What Neo4j's long-term memory holds: `relate pull`'s statements. Every
/// node of Monk's labels, then the relationships between them.
const PULL: &str = "MATCH (n) WHERE n:Note OR n:Entity OR n:Tag RETURN n; \
                    MATCH (a:Note)-[r:LINKS_TO|ABOUT|MENTIONS|TAGGED]->(b) RETURN a, r, b";

/// How much a store holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    /// `Note` nodes.
    pub notes: u64,
    /// `Entity` nodes.
    pub entities: u64,
    /// `Tag` nodes.
    pub tags: u64,
    /// Relationships.
    pub relationships: u64,
}

/// Count what the store at `store` holds (read-only).
pub fn counts(relate_bin: &Path, store: &Path) -> Result<Counts, MemoryError> {
    let rows = Relate::new(relate_bin, store).read_only().query(
        "OPTIONAL MATCH (n:Note) WITH count(n) AS notes \
         OPTIONAL MATCH (e:Entity) WITH notes, count(e) AS entities \
         OPTIONAL MATCH (t:Tag) WITH notes, entities, count(t) AS tags \
         OPTIONAL MATCH ()-[r]->() RETURN notes, entities, tags, count(r) AS rels",
        &params! {},
    )?;
    let n = |k: &str| {
        rows.first()
            .and_then(|r| r.get(k))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    Ok(Counts {
        notes: n("notes"),
        entities: n("entities"),
        tags: n("tags"),
        relationships: n("rels"),
    })
}

/// Pull long-term memory from Neo4j into a new store at `dest`, which must
/// not exist yet, and give it the memory store's schema. The current store
/// is not touched.
pub fn pull(relate_bin: &Path, env: &Neo4jEnv, dest: &Path) -> Result<Counts, MemoryError> {
    if dest.exists() {
        return Err(MemoryError::Refused(format!(
            "{} already exists; move it away first",
            dest.display()
        )));
    }
    let origin = env.query_api_origin()?;
    let mut cmd = command(relate_bin, env);
    cmd.env("NEO4J_URI", &origin)
        .arg("pull")
        .arg("--query")
        .arg(PULL)
        .arg("--database")
        .arg(dest);
    run(relate_bin, &mut cmd, "pull")?;
    // The constraints also check the pull: a key held twice fails here.
    MemoryStore::open(relate_bin, dest)?;
    counts(relate_bin, dest)
}

/// Copy the snapshot `file` into a new store at `dest`, which must not
/// exist yet, and check it against the memory store's schema. The current
/// store is not touched; [`swap`] puts the copy in place.
pub fn from_snapshot(relate_bin: &Path, file: &Path, dest: &Path) -> Result<Counts, MemoryError> {
    if dest.exists() {
        return Err(MemoryError::Refused(format!(
            "{} already exists; move it away first",
            dest.display()
        )));
    }
    if !file.exists() {
        return Err(MemoryError::Refused(format!(
            "no snapshot at {}",
            file.display()
        )));
    }
    clone(relate_bin, file, dest)?;
    MemoryStore::open(relate_bin, dest)?;
    counts(relate_bin, dest)
}

/// `relate clone from to`.
fn clone(relate_bin: &Path, from: &Path, to: &Path) -> Result<(), MemoryError> {
    let mut cmd = std::process::Command::new(monk_graph::program(relate_bin));
    monk_core::process::no_console(&mut cmd)
        .arg("clone")
        .arg(from)
        .arg(to);
    run(relate_bin, &mut cmd, "clone").map(drop)
}

/// Put the store at `pulled` in place of `store`. The store it replaces is
/// renamed `<store>.before-restore-<stamp>` and returned.
pub fn swap(store: &Path, pulled: &Path, stamp: &str) -> Result<Option<PathBuf>, MemoryError> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| MemoryError::Io { path, source }
    };
    let kept = if store.exists() {
        let kept = sibling(store, &format!("before-restore-{stamp}"));
        std::fs::rename(store, &kept).map_err(io(store))?;
        Some(kept)
    } else {
        None
    };
    std::fs::rename(pulled, store).map_err(io(pulled))?;
    Ok(kept)
}

/// Copy the store into `<dir>/<stamp>.rl`, a single file that `relate`
/// opens like a store. The store is only read.
pub fn snapshot(
    relate_bin: &Path,
    store: &Path,
    dir: &Path,
    stamp: &str,
) -> Result<PathBuf, MemoryError> {
    std::fs::create_dir_all(dir).map_err(|source| MemoryError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let dest = dir.join(format!("{stamp}.rl"));
    if dest.exists() {
        return Err(MemoryError::Refused(format!(
            "a snapshot named {} is there already",
            dest.display()
        )));
    }
    clone(relate_bin, store, &dest)?;
    Ok(dest)
}
