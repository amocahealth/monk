//! Scan a vault and sync it into the harness graph: the one operation behind
//! both `monk index` and `monk watch`.

use std::thread;
use std::time::Duration;

use monk_core::Note;
use monk_vault::{ScanIssue, Vault, VaultError};

use crate::{GraphError, Relate, SyncReport, sync_vault, sync_vault_full};

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error(transparent)]
    Vault(#[from] VaultError),
    #[error(transparent)]
    Graph(#[from] GraphError),
}

#[derive(Debug)]
pub struct IndexOutcome {
    /// The scan that was synced, sorted by id.
    pub notes: Vec<Note>,
    /// Files that could not be read; they were left out of the graph.
    pub issues: Vec<ScanIssue>,
    pub report: SyncReport,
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
        let synced = if full {
            sync_vault_full(relate, &scan.notes)
        } else {
            sync_vault(relate, &scan.notes)
        };
        match synced {
            Ok(report) => {
                return Ok(IndexOutcome {
                    notes: scan.notes,
                    issues: scan.issues,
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
