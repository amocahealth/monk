//! Note history (docs/adr/0008): copies of earlier versions in
//! `.monk/history/`, stored once per content under their BLAKE3 hash, with
//! an append-only log of which path had which content when.
//!
//! [`Vault::apply_patch`] and [`Vault::apply_op`] take a snapshot before
//! they write; `monk watch` takes one whenever a note changes.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use monk_core::{MONK_DIR, Note};
use serde::{Deserialize, Serialize};

use crate::Vault;
use crate::edit::hash_bytes;

/// Why the history store could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    /// Reading or writing a file in `.monk/history/` failed.
    #[error("history store {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
}

/// One saved version of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Vault-relative path the content had.
    pub path: String,
    /// BLAKE3 hex of the content.
    pub hash: String,
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    /// What took it: `watch`, `patch`, `move`, `trash`, `restore`, `save` (the desktop app),
    /// `sync` (a change pulled in from git).
    pub reason: String,
    /// Content length in bytes.
    pub size: u64,
}

/// What [`History::prune`] removed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    /// Snapshots dropped from the log.
    pub snapshots: usize,
    /// Stored contents deleted because no snapshot refers to them.
    pub objects: usize,
}

/// The history store of one vault.
pub struct History {
    dir: PathBuf,
    /// Latest snapshot per path (hash, time), loaded on first use, so an
    /// unchanged file is not logged twice.
    latest: Mutex<Option<HashMap<String, (String, i64)>>>,
}

impl History {
    /// The store at `.monk/history/` under `vault_root`. Nothing is read or
    /// created until it is used.
    pub fn new(vault_root: &Path) -> Self {
        History {
            dir: vault_root.join(MONK_DIR).join("history"),
            latest: Mutex::new(None),
        }
    }

    /// The store in `dir` (a project's, kept outside its folder).
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        History {
            dir: dir.into(),
            latest: Mutex::new(None),
        }
    }

    /// Save `bytes` as the content of `path`, unless it is already the
    /// latest snapshot of that path. Returns whether a snapshot was added.
    pub fn snapshot(&self, path: &str, bytes: &[u8], reason: &str) -> Result<bool, HistoryError> {
        self.snapshot_unless_recent(path, bytes, reason, 0)
    }

    /// [`History::snapshot`], but only if the newest snapshot of `path` is
    /// at least `interval_ms` old: frequent saves keep one version per
    /// interval, like Obsidian's file recovery. A path with no snapshot yet
    /// always gets one.
    pub fn snapshot_unless_recent(
        &self,
        path: &str,
        bytes: &[u8],
        reason: &str,
        interval_ms: i64,
    ) -> Result<bool, HistoryError> {
        let hash = hash_bytes(bytes);
        let now = now_ms();
        let mut guard = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        let latest = self.loaded(&mut guard)?;
        match latest.get(path) {
            Some((h, _)) if *h == hash => return Ok(false),
            Some((_, at)) if now - at < interval_ms => return Ok(false),
            _ => {}
        }
        let object = self.object_path(&hash);
        if !object.exists() {
            let dir = object.parent().expect("objects live in a folder");
            fs::create_dir_all(dir).map_err(|e| self.io(dir, e))?;
            let tmp = object.with_extension("tmp");
            fs::write(&tmp, bytes)
                .and_then(|()| fs::rename(&tmp, &object))
                .map_err(|e| self.io(&object, e))?;
        }
        let line = serde_json::to_string(&Snapshot {
            path: path.to_owned(),
            hash: hash.clone(),
            at: now,
            reason: reason.to_owned(),
            size: bytes.len() as u64,
        })
        .expect("a snapshot serializes");
        let log = self.log_path();
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .and_then(|mut f| writeln!(f, "{line}"))
            .map_err(|e| self.io(&log, e))?;
        latest.insert(path.to_owned(), (hash, now));
        Ok(true)
    }

    /// The hash of the newest snapshot of `path`.
    pub fn latest(&self, path: &str) -> Result<Option<String>, HistoryError> {
        let mut guard = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.loaded(&mut guard)?.get(path).map(|(h, _)| h.clone()))
    }

    fn loaded<'g>(
        &self,
        cache: &'g mut Option<HashMap<String, (String, i64)>>,
    ) -> Result<&'g mut HashMap<String, (String, i64)>, HistoryError> {
        if cache.is_none() {
            *cache = Some(
                self.log()?
                    .into_iter()
                    .map(|s| (s.path, (s.hash, s.at)))
                    .collect(),
            );
        }
        Ok(cache.as_mut().expect("loaded above"))
    }

    /// Snapshots of `path`, newest first.
    pub fn of(&self, path: &str) -> Result<Vec<Snapshot>, HistoryError> {
        let mut out: Vec<Snapshot> = self.log()?.into_iter().filter(|s| s.path == path).collect();
        out.reverse();
        Ok(out)
    }

    /// The content of a snapshot.
    pub fn read(&self, hash: &str) -> Result<Vec<u8>, HistoryError> {
        let path = self.object_path(hash);
        fs::read(&path).map_err(|e| self.io(&path, e))
    }

    /// Apply the retention policy: keep every snapshot younger than
    /// `keep_days`, then the newest per path and day; then drop the oldest
    /// until the stored content fits in `max_mb`. The newest snapshot of a
    /// path is always kept. Objects no snapshot refers to are deleted.
    pub fn prune(&self, keep_days: u32, max_mb: u64) -> Result<Pruned, HistoryError> {
        self.prune_at(keep_days, max_mb, now_ms())
    }

    fn prune_at(&self, keep_days: u32, max_mb: u64, now: i64) -> Result<Pruned, HistoryError> {
        let log = self.log()?;
        if log.is_empty() {
            return Ok(Pruned::default());
        }
        const DAY_MS: i64 = 86_400_000;
        let cutoff = now - i64::from(keep_days) * DAY_MS;
        let newest: HashMap<&str, usize> = log
            .iter()
            .enumerate()
            .map(|(i, s)| (s.path.as_str(), i))
            .collect();
        // Walk newest first so the first snapshot seen per (path, day) is
        // the one kept.
        let mut keep = vec![false; log.len()];
        let mut seen_days: HashSet<(&str, i64)> = HashSet::new();
        for (i, s) in log.iter().enumerate().rev() {
            keep[i] = newest[s.path.as_str()] == i
                || s.at >= cutoff
                || seen_days.insert((s.path.as_str(), s.at.div_euclid(DAY_MS)));
        }
        // Size cap, counting each object once, dropping oldest first.
        let budget = max_mb.saturating_mul(1024 * 1024);
        let mut sizes: HashMap<&str, u64> = HashMap::new();
        for (i, s) in log.iter().enumerate() {
            if keep[i] {
                sizes.insert(s.hash.as_str(), s.size);
            }
        }
        let mut total: u64 = sizes.values().sum();
        let mut refs: HashMap<&str, usize> = HashMap::new();
        for (i, s) in log.iter().enumerate() {
            if keep[i] {
                *refs.entry(s.hash.as_str()).or_default() += 1;
            }
        }
        for (i, s) in log.iter().enumerate() {
            if total <= budget {
                break;
            }
            if !keep[i] || newest[s.path.as_str()] == i {
                continue;
            }
            keep[i] = false;
            let n = refs.get_mut(s.hash.as_str()).expect("counted above");
            *n -= 1;
            if *n == 0 {
                total -= s.size;
            }
        }

        let dropped = keep.iter().filter(|k| !**k).count();
        let live: HashSet<&str> = log
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .map(|(s, _)| s.hash.as_str())
            .collect();
        if dropped > 0 {
            let mut text = String::new();
            for (s, _) in log.iter().zip(&keep).filter(|(_, k)| **k) {
                text.push_str(&serde_json::to_string(s).expect("a snapshot serializes"));
                text.push('\n');
            }
            let path = self.log_path();
            let tmp = path.with_extension("tmp");
            fs::write(&tmp, text)
                .and_then(|()| fs::rename(&tmp, &path))
                .map_err(|e| self.io(&path, e))?;
        }
        let mut objects = 0;
        let objects_dir = self.dir.join("objects");
        for entry in walkdir::WalkDir::new(&objects_dir)
            .min_depth(2)
            .max_depth(2)
        {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name().to_string_lossy();
            if entry.file_type().is_file() && !live.contains(name.as_ref()) {
                fs::remove_file(entry.path()).map_err(|e| self.io(entry.path(), e))?;
                objects += 1;
            }
        }
        Ok(Pruned {
            snapshots: dropped,
            objects,
        })
    }

    /// Every snapshot, oldest first. Lines that do not parse are skipped.
    fn log(&self) -> Result<Vec<Snapshot>, HistoryError> {
        let path = self.log_path();
        match fs::read_to_string(&path) {
            Ok(text) => Ok(text
                .lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(self.io(&path, e)),
        }
    }

    fn log_path(&self) -> PathBuf {
        self.dir.join("log.jsonl")
    }

    fn object_path(&self, hash: &str) -> PathBuf {
        let prefix = hash.get(..2).unwrap_or("00");
        self.dir.join("objects").join(prefix).join(hash)
    }

    fn io(&self, path: &Path, source: std::io::Error) -> HistoryError {
        HistoryError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

impl Vault {
    /// Snapshot every note whose content is not its newest snapshot yet
    /// (`monk watch` calls this after each re-index). Returns how many were
    /// taken. A note that cannot be read is skipped; the next call retries.
    pub fn snapshot_notes(&self, notes: &[Note], reason: &str) -> Result<usize, HistoryError> {
        let mut taken = 0;
        for note in notes {
            if self.history().latest(&note.path)?.as_deref() == Some(note.hash.as_str()) {
                continue;
            }
            let Ok(bytes) = fs::read(self.root().join(&note.path)) else {
                continue;
            };
            if self.history().snapshot(&note.path, &bytes, reason)? {
                taken += 1;
            }
        }
        Ok(taken)
    }
}

/// The hash snapshots are stored under (BLAKE3 hex), to compare a file
/// with its versions.
pub fn hash_of(bytes: &[u8]) -> String {
    hash_bytes(bytes)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_are_deduplicated_per_path() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::new(dir.path());
        assert!(h.snapshot("A.md", b"one", "watch").unwrap());
        assert!(
            !h.snapshot("A.md", b"one", "patch").unwrap(),
            "same as latest"
        );
        assert!(h.snapshot("A.md", b"two", "watch").unwrap());
        assert!(h.snapshot("B.md", b"one", "watch").unwrap(), "other path");
        assert!(h.snapshot("A.md", b"one", "patch").unwrap(), "back to one");

        let a = h.of("A.md").unwrap();
        assert_eq!(
            a.iter().map(|s| s.reason.as_str()).collect::<Vec<_>>(),
            ["patch", "watch", "watch"]
        );
        assert_eq!(h.read(&a[1].hash).unwrap(), b"two");
        // "one" is stored once for both paths.
        let objects = walkdir::WalkDir::new(dir.path().join(".monk/history/objects"))
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .count();
        assert_eq!(objects, 2);

        // A new handle reads the log back and still deduplicates.
        let h = History::new(dir.path());
        assert!(!h.snapshot("A.md", b"one", "watch").unwrap());
    }

    #[test]
    fn prune_keeps_recent_then_daily_then_fits_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::new(dir.path());
        const DAY: i64 = 86_400_000;
        let now = 100 * DAY;
        let lines: Vec<Snapshot> = [
            (10 * DAY + 1, "old-a"),
            (10 * DAY + 2, "old-b"), // same day: only this one stays
            (11 * DAY, "old-c"),
            (now - 1, "recent-a"),
            (now, "recent-b"),
        ]
        .into_iter()
        .map(|(at, text)| {
            h.snapshot("A.md", text.as_bytes(), "watch").unwrap();
            Snapshot {
                path: "A.md".into(),
                hash: hash_bytes(text.as_bytes()),
                at,
                reason: "watch".into(),
                size: text.len() as u64,
            }
        })
        .collect();
        // Rewrite the log with the chosen times.
        let text: String = lines
            .iter()
            .map(|s| serde_json::to_string(s).unwrap() + "\n")
            .collect();
        fs::write(h.log_path(), text).unwrap();

        let pruned = h.prune_at(30, 100, now).unwrap();
        assert_eq!(
            pruned,
            Pruned {
                snapshots: 1,
                objects: 1
            }
        );
        let kept: Vec<_> = h.of("A.md").unwrap().into_iter().map(|s| s.at).collect();
        assert_eq!(kept, [now, now - 1, 11 * DAY, 10 * DAY + 2]);

        // A zero cap drops everything but the newest snapshot.
        let pruned = h.prune_at(30, 0, now).unwrap();
        assert_eq!(pruned.snapshots, 3);
        let kept = h.of("A.md").unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(h.read(&kept[0].hash).unwrap(), b"recent-b");
    }
}
