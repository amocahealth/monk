//! Scan a vault and sync it into the harness graph: the one operation behind
//! both `monk index` and `monk watch`.

use std::thread;
use std::time::Duration;

use monk_core::Note;
use monk_vault::{ScanIssue, Vault, VaultError};

use crate::{GraphError, Relate, SyncReport, sync_vault_with};

/// Why indexing failed.
#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    /// Scanning the vault failed.
    #[error(transparent)]
    Vault(#[from] VaultError),
    /// Writing the graph failed (after any retries).
    #[error(transparent)]
    Graph(#[from] GraphError),
}

/// What [`index_vault`] scanned and wrote.
#[derive(Debug)]
pub struct IndexOutcome {
    /// The scan that was synced, sorted by id.
    pub notes: Vec<Note>,
    /// Files that could not be read; they were left out of the graph.
    pub issues: Vec<ScanIssue>,
    /// `.canvas` files that could not be parsed, with the reason; they
    /// were left out of the graph.
    pub bad_canvases: Vec<(String, String)>,
    /// What the sync changed in the graph.
    pub report: SyncReport,
    /// Working memory replayed from the agent's logs into a graph that had
    /// lost it (docs/adr/0013).
    pub restored: crate::working::Restored,
}

/// Scan `vault` and bring the graph up to date.
///
/// A retryable graph error (another process holds the store) is retried up
/// to `retries` times, re-scanning each time so the retry sees the newest
/// files. Any other error is returned at once.
pub fn index_vault(
    vault: &Vault,
    relate: &Relate,
    retries: u32,
) -> Result<IndexOutcome, IndexError> {
    index(vault, relate, retries, false)
}

/// [`index_vault`], rewriting every note and edge rather than only those
/// that can have changed (`monk index --full`).
pub fn index_vault_full(
    vault: &Vault,
    relate: &Relate,
    retries: u32,
) -> Result<IndexOutcome, IndexError> {
    index(vault, relate, retries, true)
}

fn index(
    vault: &Vault,
    relate: &Relate,
    retries: u32,
    full: bool,
) -> Result<IndexOutcome, IndexError> {
    let mut attempt = 0;
    loop {
        let lock = crate::sync_lock(vault.root());
        let scan = vault.scan()?;
        let (canvases, bad) = monk_vault::canvas::load_all(vault, &scan.files, &scan.notes);
        let synced = sync_vault_with(relate, &scan.notes, &canvases, full)
            .and_then(|report| Ok((report, crate::working::restore(relate, vault.root())?)));
        match synced {
            Ok((report, restored)) => {
                return Ok(IndexOutcome {
                    restored,
                    notes: scan.notes,
                    issues: scan.issues,
                    bad_canvases: bad,
                    report,
                });
            }
            Err(e) if e.is_retryable() && attempt < retries => {
                drop(lock);
                attempt += 1;
                thread::sleep(Duration::from_millis(250 * u64::from(attempt)));
            }
            Err(e) => return Err(e.into()),
        }
    }
}
