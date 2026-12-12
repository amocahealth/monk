//! Why a mission operation failed.

use std::path::PathBuf;

/// Why a mission operation failed.
#[derive(Debug, thiserror::Error)]
pub enum MissionError {
    /// The mission store could not be read or written.
    #[error(transparent)]
    Graph(#[from] monk_graph::GraphError),
    /// Seeding from packs, or exporting one, failed.
    #[error(transparent)]
    Pack(#[from] monk_graph::pack::PackError),
    /// A sub-agent could not run.
    #[error(transparent)]
    Agent(#[from] monk_agent::AgentError),
    /// The vault could not be read.
    #[error(transparent)]
    Vault(#[from] monk_vault::VaultError),
    /// A file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The request makes no sense as it stands; the message says why.
    #[error("{0}")]
    Invalid(String),
    /// No mission has this id.
    #[error("no mission {0}: `monk mission list` shows them")]
    NotFound(String),
    /// Another process is running the mission.
    #[error("mission {0} is running in another process")]
    Busy(String),
}

pub(crate) fn io(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> MissionError + '_ {
    move |source| MissionError::Io {
        path: path.to_path_buf(),
        source,
    }
}
