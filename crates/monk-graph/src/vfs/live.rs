//! The live projector: the vault kept parsed in memory, and each change
//! projected into the graph as soon as the watcher reports it, one file at
//! a time (docs/adr/0034).

use std::path::{Component, Path};
use std::thread;
use std::time::Duration;

use monk_core::Note;
use monk_vault::canvas::CanvasIndex;
use monk_vault::{Batch, ScanIssue, Vault};

use crate::{GraphError, GraphState, IndexError, Relate, SyncReport, sync_state};

/// The vault as the graph holds it: every note parsed, every other file
/// listed, the canvases read, and what the graph was last told.
///
/// A `LiveVault` assumes its process is the graph's only writer (the app,
/// `monk watch`): after a sync it remembers what it wrote instead of
/// reading the graph back. After an error it reads the graph again.
pub struct LiveVault {
    notes: Vec<Note>,
    files: Vec<String>,
    canvases: Vec<CanvasIndex>,
    bad_canvases: Vec<(String, String)>,
    state: Option<GraphState>,
}

/// What one [`LiveVault::load`] or [`LiveVault::apply`] did.
#[derive(Debug, Default)]
pub struct LiveOutcome {
    /// What the sync changed in the graph.
    pub report: SyncReport,
    /// Files that could not be read; they are left out of the graph.
    pub issues: Vec<ScanIssue>,
    /// The batch could not be applied file by file (a folder moved, events
    /// were lost, a project), so the whole vault was scanned again.
    pub rescanned: bool,
    /// Working memory replayed from the agent's logs (on load only).
    pub restored: crate::working::Restored,
}

impl LiveVault {
    /// Scan `vault` and bring the graph up to date, as `monk index` does.
    /// A retryable error (another process holds the store) is retried up to
    /// `retries` times.
    pub fn load(
        vault: &Vault,
        relate: &Relate,
        retries: u32,
    ) -> Result<(LiveVault, LiveOutcome), IndexError> {
        let mut live = LiveVault {
            notes: Vec::new(),
            files: Vec::new(),
            canvases: Vec::new(),
            bad_canvases: Vec::new(),
            state: None,
        };
        let mut outcome = live.rescan(vault, relate, retries)?;
        outcome.restored = crate::working::restore(relate, vault.root())?;
        Ok((live, outcome))
    }

    /// Every note, sorted by id.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The note with this id.
    pub fn note(&self, id: &str) -> Option<&Note> {
        self.notes
            .binary_search_by(|n| n.id.as_str().cmp(id))
            .ok()
            .map(|i| &self.notes[i])
    }

    /// Every file that is not a note (attachments, `.base`, `.canvas`),
    /// vault paths, sorted.
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// `.canvas` files that could not be parsed, with the reason.
    pub fn bad_canvases(&self) -> &[(String, String)] {
        &self.bad_canvases
    }

    /// What the graph holds, as this process last wrote it; `None` after an
    /// error, until the next sync reads it again.
    pub fn state(&self) -> Option<&GraphState> {
        self.state.as_ref()
    }

    /// Project the changes in `batch` (vault-relative paths): only the
    /// files it names are read again. A batch that cannot be applied that
    /// way (lost events, a folder, a project) scans the whole vault.
    pub fn apply(
        &mut self,
        vault: &Vault,
        relate: &Relate,
        batch: &Batch,
        retries: u32,
    ) -> Result<LiveOutcome, IndexError> {
        let folder = |p: &Path| p.extension().is_none() || vault.root().join(p).is_dir();
        if batch.rescan || vault.is_project() || batch.paths.iter().any(|p| folder(p)) {
            return self.rescan(vault, relate, retries);
        }
        let rels: Vec<String> = batch.paths.iter().map(|p| slash(p)).collect();
        let issues = self.reload(vault, &rels);
        let mut outcome = self.sync(vault, relate, retries)?;
        outcome.issues = issues;
        Ok(outcome)
    }

    /// Read these vault paths again (notes or other files; a path that no
    /// longer exists is dropped) without syncing: for a caller that has
    /// just written them and syncs next.
    pub fn reload(&mut self, vault: &Vault, rels: &[String]) -> Vec<ScanIssue> {
        let r = vault.reload_paths(&mut self.notes, &mut self.files, rels);
        let has_canvases = self
            .files
            .iter()
            .any(|f| f.to_ascii_lowercase().ends_with(".canvas"));
        if r.files_changed || (has_canvases && !(r.read.is_empty() && r.removed.is_empty())) {
            self.load_canvases(vault);
        }
        r.issues
    }

    /// Sync the notes held now into the graph.
    pub fn sync(
        &mut self,
        vault: &Vault,
        relate: &Relate,
        retries: u32,
    ) -> Result<LiveOutcome, IndexError> {
        let mut attempt = 0;
        loop {
            let lock = crate::sync_lock(vault.root());
            let synced = (|| -> Result<SyncReport, GraphError> {
                let state = match self.state.as_mut() {
                    Some(s) => s,
                    None => self.state.insert(GraphState::read(relate)?),
                };
                sync_state(relate, &self.notes, &self.canvases, false, state)
            })();
            match synced {
                Ok(report) => {
                    return Ok(LiveOutcome {
                        report,
                        ..LiveOutcome::default()
                    });
                }
                Err(e) => {
                    // What the graph holds is no longer known for sure.
                    self.state = None;
                    if e.is_retryable() && attempt < retries {
                        drop(lock);
                        attempt += 1;
                        thread::sleep(Duration::from_millis(250 * u64::from(attempt)));
                    } else {
                        return Err(e.into());
                    }
                }
            }
        }
    }

    fn rescan(
        &mut self,
        vault: &Vault,
        relate: &Relate,
        retries: u32,
    ) -> Result<LiveOutcome, IndexError> {
        let scan = vault.scan()?;
        self.notes = scan.notes;
        self.files = scan.files;
        self.load_canvases(vault);
        let mut outcome = self.sync(vault, relate, retries)?;
        outcome.issues = scan.issues;
        outcome.rescanned = true;
        Ok(outcome)
    }

    fn load_canvases(&mut self, vault: &Vault) {
        let (canvases, bad) = monk_vault::canvas::load_all(vault, &self.files, &self.notes);
        self.canvases = canvases;
        self.bad_canvases = bad;
    }
}

fn slash(p: &Path) -> String {
    p.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}
