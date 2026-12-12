//! Watch a vault for note changes and hand them out in debounced batches.
//!
//! The watcher only reports *that* notes changed (and which paths, for
//! display). Callers re-scan the whole vault: the scan is cheap and the graph
//! sync skips unchanged notes by hash, so re-scanning is simpler and more
//! robust than trusting individual events (which editors and platforms emit
//! very differently).

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::SKIP_DIRS;

/// Why watching failed.
#[derive(Debug, thiserror::Error)]
pub enum WatchError {
    /// The watcher could not start on the vault.
    #[error("cannot watch {path}: {source}")]
    Start {
        /// The vault root.
        path: PathBuf,
        /// What went wrong.
        source: notify::Error,
    },
    /// The platform's watcher reported an error while running.
    #[error("file watcher failed: {0}")]
    Notify(#[from] notify::Error),
}

/// How events are grouped into one batch.
#[derive(Debug, Clone, Copy)]
pub struct Debounce {
    /// A batch ends once no relevant event arrived for this long.
    pub quiet: Duration,
    /// A batch ends after this long even while events keep coming (a large
    /// `git checkout`, a sync client), so the graph never falls far behind.
    pub max_wait: Duration,
}

impl Default for Debounce {
    fn default() -> Self {
        Debounce {
            quiet: Duration::from_millis(500),
            max_wait: Duration::from_secs(5),
        }
    }
}

/// Changes collected over one debounce window.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Batch {
    /// Vault-relative paths that changed, sorted.
    pub paths: BTreeSet<PathBuf>,
    /// The platform dropped events (e.g. inotify queue overflow): the paths
    /// are incomplete, so re-scan everything. Callers re-scan anyway.
    pub rescan: bool,
}

/// A running watch on one vault's notes. Stops when dropped.
pub struct VaultWatcher {
    // Dropping the watcher stops the events; keep it alive with the receiver.
    _watcher: RecommendedWatcher,
    rx: Receiver<notify::Result<Event>>,
    roots: Vec<PathBuf>,
    /// A project's own ignore rules: changes there (build output) are not
    /// reported.
    ignores: Option<ignore::gitignore::Gitignore>,
}

impl VaultWatcher {
    /// Start watching `root` recursively.
    pub fn new(root: &Path) -> Result<Self, WatchError> {
        let (tx, rx) = mpsc::channel();
        let start = |source| WatchError::Start {
            path: root.to_path_buf(),
            source,
        };
        let mut watcher = notify::recommended_watcher(tx).map_err(start)?;
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(start)?;
        // Events may carry the canonical path (`/private/tmp` on macOS, or a
        // symlinked vault's target), so accept both spellings of the root.
        let mut roots = vec![root.to_path_buf()];
        if let Ok(canonical) = root.canonicalize()
            && canonical != root
        {
            roots.push(canonical);
        }
        Ok(VaultWatcher {
            _watcher: watcher,
            rx,
            roots,
            ignores: None,
        })
    }

    /// Start watching the project at `root`: like [`VaultWatcher::new`],
    /// but paths its `.gitignore` leaves out (`target/`, `dist/`) are never
    /// reported, so a build does not cause a re-scan per file it writes.
    pub fn project(root: &Path) -> Result<Self, WatchError> {
        let mut w = VaultWatcher::new(root)?;
        w.ignores = Some(crate::project::root_ignores(root));
        Ok(w)
    }

    /// Block until notes change, then keep collecting until the vault has
    /// been quiet for `debounce.quiet` (or `debounce.max_wait` has passed).
    ///
    /// Returns `Ok(None)` if `idle_timeout` passes with no relevant change,
    /// or if the watcher has shut down.
    pub fn next_batch(
        &self,
        debounce: Debounce,
        idle_timeout: Option<Duration>,
    ) -> Result<Option<Batch>, WatchError> {
        let mut batch = Batch::default();
        let idle_deadline = idle_timeout.map(|t| Instant::now() + t);
        let mut batch_started: Option<Instant> = None;

        loop {
            let wait = match batch_started {
                None => idle_deadline.map(|d| d.saturating_duration_since(Instant::now())),
                Some(start) => {
                    let cap = (start + debounce.max_wait).saturating_duration_since(Instant::now());
                    Some(debounce.quiet.min(cap))
                }
            };
            let received = match wait {
                Some(w) => self.rx.recv_timeout(w),
                None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match received {
                Ok(event) => {
                    if self.absorb(event?, &mut batch) && batch_started.is_none() {
                        batch_started = Some(Instant::now());
                    }
                }
                Err(RecvTimeoutError::Timeout) if batch_started.is_some() => {
                    return Ok(Some(batch));
                }
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => {
                    return Ok(batch_started.map(|_| batch));
                }
            }
        }
    }

    /// Add an event's relevant paths to the batch; true if anything was added.
    fn absorb(&self, event: Event, batch: &mut Batch) -> bool {
        if event.need_rescan() {
            batch.rescan = true;
            return true;
        }
        let mut added = false;
        for path in &event.paths {
            if let Some(rel) = self.relative(path)
                && is_relevant(&rel, &event.kind)
                && !self
                    .ignores
                    .as_ref()
                    .is_some_and(|i| crate::project::is_ignored(i, &rel, path.is_dir()))
            {
                batch.paths.insert(rel);
                added = true;
            }
        }
        added
    }

    fn relative(&self, path: &Path) -> Option<PathBuf> {
        self.roots
            .iter()
            .find_map(|root| path.strip_prefix(root).ok())
            .map(Path::to_path_buf)
    }
}

/// Whether an event on vault-relative `rel` can change the graph.
///
/// - Never anything under `.monk/` (Relate writes there: watching it would
///   re-index forever), `.git/`, `.obsidian/` and the other skipped dirs.
/// - Never editor droppings: `.#lock` files, `~` backups, swap files.
/// - `.md`, `.base` and `.canvas` files, and text files the code editor
///   opens, on create, write, rename or delete.
/// - A path without an extension on create, rename or delete: it may be a
///   folder of notes that was copied in, moved or removed, whose per-file
///   events can be missing (files created before the new folder is watched).
/// - An attachment (`.png`, `.pdf`, …) on create, rename or delete: a link to
///   it may now resolve, or no longer (docs/adr/0034). Writes to it do not
///   count.
/// - Reads and metadata-only changes (`touch`, `chmod`) never count.
pub fn is_relevant(rel: &Path, kind: &EventKind) -> bool {
    let in_skipped_dir = rel.components().any(|c| match c {
        Component::Normal(name) => name.to_str().is_some_and(|n| SKIP_DIRS.contains(&n)),
        _ => false,
    });
    if in_skipped_dir || rel.as_os_str().is_empty() {
        return false;
    }
    let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if name.starts_with(".#") || name.ends_with('~') {
        return false;
    }
    let structural = matches!(
        kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    );
    let content = matches!(
        kind,
        EventKind::Any
            | EventKind::Create(_)
            | EventKind::Remove(_)
            | EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Name(_) | ModifyKind::Any)
    );
    // Notes, the `.base` and `.canvas` files the app shows, and the text
    // files open in the code editor.
    let editable = rel
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| crate::EDITABLE.iter().any(|x| e.eq_ignore_ascii_case(x)))
        || crate::is_text_name(rel);
    let hidden = name.starts_with('.');
    (editable && content)
        || (structural && rel.extension().is_none())
        || (structural && !hidden && crate::is_attachment(&rel.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use notify::event::{AccessKind, CreateKind, DataChange, MetadataKind, RemoveKind, RenameMode};

    use super::*;

    fn relevant(path: &str, kind: EventKind) -> bool {
        is_relevant(Path::new(path), &kind)
    }

    #[test]
    fn markdown_content_changes_count() {
        let write = EventKind::Modify(ModifyKind::Data(DataChange::Content));
        assert!(relevant("Note.md", write));
        assert!(relevant(
            "Deep/Folder/Note.MD",
            EventKind::Create(CreateKind::File)
        ));
        assert!(relevant("Note.md", EventKind::Remove(RemoveKind::File)));
        assert!(relevant(
            "Note.md",
            EventKind::Modify(ModifyKind::Name(RenameMode::To))
        ));
        assert!(relevant("Note.md", EventKind::Any));
        assert!(relevant("Reading.base", write));
        assert!(relevant("Board.canvas", write));
    }

    #[test]
    fn state_dirs_never_count() {
        let write = EventKind::Modify(ModifyKind::Data(DataChange::Any));
        assert!(!relevant(".monk/graph/wal/00000002.log", write));
        assert!(!relevant(".monk/graph/Note/A.md", write));
        assert!(!relevant(".git/index", write));
        assert!(!relevant("sub/.obsidian/workspace.md", write));
        assert!(!relevant(".monk", EventKind::Remove(RemoveKind::Folder)));
    }

    #[test]
    fn noise_never_counts() {
        let write = EventKind::Modify(ModifyKind::Data(DataChange::Any));
        assert!(!relevant(".#Note.md", write));
        assert!(!relevant("Note.md~", write));
        assert!(!relevant(".Note.md.swp", write));
        assert!(!relevant("image.png", write));
        assert!(relevant("src/main.rs", write), "code files count");
        assert!(relevant("Makefile", write));
        assert!(!relevant("Note.md", EventKind::Access(AccessKind::Any)));
        assert!(!relevant(
            "Note.md",
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any))
        ));
    }

    #[test]
    fn folder_moves_count() {
        assert!(relevant("Projects", EventKind::Remove(RemoveKind::Folder)));
        assert!(relevant(
            "Projects",
            EventKind::Modify(ModifyKind::Name(RenameMode::From))
        ));
        assert!(relevant("Projects", EventKind::Create(CreateKind::Folder)));
    }

    #[test]
    fn attachments_count_when_they_come_and_go() {
        assert!(relevant("img/a.png", EventKind::Create(CreateKind::File)));
        assert!(relevant("img/a.png", EventKind::Remove(RemoveKind::File)));
        assert!(!relevant(
            "img/a.png",
            EventKind::Modify(ModifyKind::Data(DataChange::Any))
        ));
        assert!(!relevant(
            ".hidden.png",
            EventKind::Create(CreateKind::File)
        ));
    }
}
