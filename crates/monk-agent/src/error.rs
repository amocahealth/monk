#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    /// No usable credentials, or an `[agent]` server that may not be used.
    #[error("{0}")]
    Credentials(String),
    #[error("cannot reach the model server: {0}")]
    Http(String),
    /// The API answered with an error (`type` is e.g. `rate_limit_error`).
    #[error("the model server answered {status} {kind}: {message}")]
    Api {
        status: u16,
        kind: String,
        message: String,
    },
    /// The event stream broke or held something that does not parse.
    #[error("bad response stream: {0}")]
    Stream(String),
    #[error(transparent)]
    Graph(#[from] monk_graph::GraphError),
    #[error(transparent)]
    Index(#[from] monk_graph::IndexError),
    #[error(transparent)]
    Vault(#[from] monk_vault::VaultError),
    #[error(transparent)]
    Edit(#[from] monk_vault::EditError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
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
