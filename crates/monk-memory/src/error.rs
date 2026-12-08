#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    /// Neo4j's address or credentials are missing or unusable.
    #[error("{0}")]
    Env(String),
    /// Monk would not do it, and why.
    #[error("{0}")]
    Refused(String),
    #[error("cannot reach Neo4j at {url}: {message}")]
    Http { url: String, message: String },
    #[error("Neo4j: {code}: {message}")]
    Neo4j { code: String, message: String },
    #[error("relate push failed: {0}")]
    Push(String),
    #[error(transparent)]
    Graph(#[from] monk_graph::GraphError),
    #[error("{path}: {source}")]
    Io {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
}
