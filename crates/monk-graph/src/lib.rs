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

pub mod queries;
mod relate;
pub mod schema;
mod sync;

pub use relate::{Params, Relate, Row};
pub use sync::{SyncReport, sync_vault};

use std::path::PathBuf;

use serde_json::Value;

#[derive(Debug, thiserror::Error)]
pub enum GraphError {
    #[error("`{0}` not found: install Relate (https://relatedb.ai) or set graph.relate_bin")]
    NotInstalled(PathBuf),
    /// The engine rejected or failed the statement. `code` is Relate's
    /// machine code: `validation_error`, `conflict`, `timeout`, ...
    #[error("graph query failed ({code}): {message}")]
    Query {
        code: String,
        message: String,
        retryable: bool,
    },
    #[error("relate exited with {status:?}: {stderr}")]
    Failed { status: Option<i32>, stderr: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("unexpected output from relate: {0}")]
    Json(#[from] serde_json::Error),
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

    /// Write conflicts and a store locked by another process are worth one
    /// retry; nothing else is.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            GraphError::Query {
                retryable: true,
                ..
            }
        )
    }
}
