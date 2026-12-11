/// Why the agent or one of its calls failed.
#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    /// No usable credentials, or an `[agent]` server that may not be used.
    #[error("{0}")]
    Credentials(String),
    /// The request did not reach the model server, or its answer was cut off.
    #[error("cannot reach the model server: {0}")]
    Http(String),
    /// The API answered with an error (`type` is e.g. `rate_limit_error`).
    #[error("the model server answered {status} {kind}: {message}")]
    Api {
        /// The HTTP status.
        status: u16,
        /// The error's `type`.
        kind: String,
        /// The error's message.
        message: String,
    },
    /// The event stream broke or held something that does not parse.
    #[error("bad response stream: {0}")]
    Stream(String),

    /// Claude Code (`claude`) failed or is not set up; the text says why.
    #[error("Claude Code: {0}")]
    ClaudeCode(String),
    /// A harness graph query or write failed.
    #[error(transparent)]
    Graph(#[from] monk_graph::GraphError),
    /// Indexing the vault failed.
    #[error(transparent)]
    Index(#[from] monk_graph::IndexError),
    /// Reading the vault failed.
    #[error(transparent)]
    Vault(#[from] monk_vault::VaultError),
    /// A vault edit failed.
    #[error(transparent)]
    Edit(#[from] monk_vault::EditError),
    /// A file could not be read or written.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// JSON could not be read or written.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl AgentError {
    /// Worth sending the same request again: rate limits, overload, server
    /// errors and dropped connections.
    pub fn is_retryable(&self) -> bool {
        match self {
            AgentError::Http(_) => true,
            AgentError::Api { status, kind, .. } => {
                matches!(status, 408 | 429 | 500..=599)
                    || kind == "overloaded_error"
                    || kind == "api_error"
            }
            _ => false,
        }
    }
}
