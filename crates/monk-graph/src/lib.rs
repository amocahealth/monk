//! Monk's graph layer.
//!
//! Two stores, two jobs (see docs/storage-tiers.md):
//!
//! - **Relate** (`.monk/graph`, embedded, always on): the *harness graph*. A
//!   derived index of the vault that can be rebuilt from the Markdown at any
//!   time, plus the agent's working memory.
//! - **Neo4j** (optional, local server): *long-term memory*. Curated,
//!   cross-vault knowledge promoted from the harness graph. Planned for
//!   phase 2; promotion will use `relate push`, which merges on the
//!   uniqueness constraints declared in [`schema`].

pub mod chart;
mod index;
pub mod map;
pub mod pack;
mod program;
pub mod queries;
mod relate;
pub mod schema;
pub mod semantic;
pub mod serve;
mod sync;
pub mod vfs;
pub mod working;

pub use index::{IndexError, IndexOutcome, index_vault, index_vault_full};
pub use program::{BUNDLED_DIR, program};
pub use relate::{Params, Relate, Row, clone_store};
pub use sync::{
    GraphState, INDEX_VERSION, PROP_PREFIX, RENAME_SIMILARITY, SyncReport, sync_state, sync_vault,
    sync_vault_full, sync_vault_with,
};

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The file [`sync_lock`] locks, in `.monk/`.
pub const SYNC_LOCK: &str = "sync.lock";

/// Take the vault's sync lock, `.monk/sync.lock`, waiting for another
/// process to finish its sync first; it is released when the file is
/// dropped. Hold it from the scan to the end of the write, so a sync never
/// writes an older scan over a newer one. Best effort: `None` when the
/// file cannot be opened or locked (a read-only vault, a file system
/// without locks), and the sync goes ahead unguarded.
pub fn sync_lock(vault_root: &Path) -> Option<File> {
    let dir = vault_root.join(monk_core::MONK_DIR);
    // Vaults set up before the lock existed: keep it out of git.
    let ignore = dir.join(".gitignore");
    if let Ok(text) = fs::read_to_string(&ignore)
        && !text.lines().any(|l| l.trim() == SYNC_LOCK)
        && let Ok(mut f) = OpenOptions::new().append(true).open(&ignore)
    {
        let sep = if text.ends_with('\n') || text.is_empty() {
            ""
        } else {
            "\n"
        };
        let _ = writeln!(f, "{sep}{SYNC_LOCK}");
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(SYNC_LOCK))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

use serde_json::Value;

/// Why a graph operation failed.
#[derive(Debug, thiserror::Error)]
pub enum GraphError {
    /// The `relate` program could not be found.
    #[error("`{0}` not found: install Relate (https://relatedb.ai) or set graph.relate_bin")]
    NotInstalled(PathBuf),
    /// The engine rejected or failed the statement. `code` is Relate's
    /// machine code: `validation_error`, `conflict`, `timeout`, ...
    #[error("graph query failed ({code}): {message}")]
    Query {
        /// Relate's machine code.
        code: String,
        /// What went wrong, for a person.
        message: String,
        /// Whether Relate says the statement may succeed if run again.
        retryable: bool,
    },
    /// `relate` (or `relate serve`) failed without an error envelope.
    #[error("relate exited with {status:?}: {stderr}")]
    Failed {
        /// The exit code, or the HTTP status from `relate serve`; `None`
        /// when there is neither.
        status: Option<i32>,
        /// What it printed on stderr, or the server's answer.
        stderr: String,
    },
    /// Starting `relate` or talking to it failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// `relate` printed something that is not the JSON expected.
    #[error("unexpected output from relate: {0}")]
    Json(#[from] serde_json::Error),
    /// Semantic search was asked of a graph whose chunks were embedded with
    /// another model, or not at all.
    #[error("{}", not_embedded(want, have.as_deref()))]
    NotEmbedded {
        /// The embedding model asked for.
        want: String,
        /// The model the chunks were embedded with; `None` if none are.
        have: Option<String>,
    },
}

fn not_embedded(want: &str, have: Option<&str>) -> String {
    match have {
        None => format!("no notes are embedded yet: run `monk index` (model {want})"),
        Some(h) => format!("notes are embedded with {h}, not {want}: run `monk index`"),
    }
}

impl GraphError {
    fn from_envelope(err: Value) -> Self {
        let field = |k: &str| {
            err.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        GraphError::Query {
            code: field("code"),
            message: field("message"),
            retryable: err
                .get("retryable")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }

    /// Write conflicts and a store locked by another process are worth a
    /// retry; nothing else is. Relate marks a lock (`code: "conflict"`,
    /// `kind: "locked"`) as not retryable, but for Monk it usually is: the
    /// holder is a short-lived `monk index` or `relate query`.
    pub fn is_retryable(&self) -> bool {
        match self {
            GraphError::Query {
                code, retryable, ..
            } => *retryable || code == "conflict",
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn locks_and_conflicts_are_retryable() {
        // What relate v1.5 prints when another process holds the store.
        let locked = GraphError::from_envelope(json!({
            "code": "conflict", "exit_code": 5, "kind": "locked",
            "message": "storage locked", "retryable": false
        }));
        assert!(locked.is_retryable());
        let syntax = GraphError::from_envelope(json!({
            "code": "validation_error", "kind": "syntax", "retryable": false
        }));
        assert!(!syntax.is_retryable());
        let flagged = GraphError::from_envelope(json!({ "code": "x", "retryable": true }));
        assert!(flagged.is_retryable());
    }
}
