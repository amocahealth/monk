/// Why a long-term memory operation failed.
#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    /// Neo4j's address or credentials are missing or unusable.
    #[error("{0}")]
    Env(String),
    /// Monk would not do it, and why.
    #[error("{0}")]
    Refused(String),
    /// The HTTP request to Neo4j failed.
    #[error("cannot reach Neo4j at {url}: {message}")]
    Http {
        /// The URL requested.
        url: String,
        /// What went wrong.
        message: String,
    },
    /// Neo4j answered with an error.
    #[error("Neo4j: {code}: {message}")]
    Neo4j {
        /// Neo4j's status code, such as `Neo.ClientError.Statement.SyntaxError`.
        code: String,
        /// Neo4j's message.
        message: String,
    },
    /// A `relate` command (`push`, `pull`, `clone`) failed.
    #[error("relate {command} failed: {message}")]
    Relate {
        /// The subcommand.
        command: &'static str,
        /// Why, as relate says it.
        message: String,
    },
    /// A Relate store could not be read or written.
    #[error(transparent)]
    Graph(#[from] monk_graph::GraphError),
    /// A file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: std::path::PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
}
