//! Language servers for Monk's code editor (docs/adr/0027): the Language
//! Server Protocol's JSON-RPC over a server's stdin and stdout
//! ([`rpc`]), a client for one server ([`Client`]), positions in the
//! encoding Monk and the server agreed on ([`pos`]), `file:` URIs
//! ([`uri`]), and the servers Monk knows how to find ([`servers`]).
//!
//! Nothing here knows about vaults or the GUI: `monk-app` decides which
//! server serves which file, only in a folder the user trusted, and turns
//! what servers send into what the editor draws.

pub mod client;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod pos;
pub mod rpc;
pub mod servers;
pub mod uri;

#[cfg(test)]
mod tests;

pub use client::{Client, Event, Progress, Reply, Sink, Spec};
pub use lsp_types as types;
pub use pos::{Encoding, LineIndex, Splice};

use std::time::Duration;

/// What went wrong talking to a server.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Reading or writing its pipes.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// It sent something that is not the protocol.
    #[error("the language server sent {0}")]
    Protocol(String),
    /// It answered with an error.
    #[error("{} (error {})", .0.message, .0.code)]
    Server(rpc::ResponseError),
    /// It is not running (it exited, or was stopped).
    #[error("the language server is not running")]
    Exited,
    /// It did not answer in time.
    #[error("the language server did not answer in {0:?}")]
    Timeout(Duration),
    /// It could not be started.
    #[error("cannot start {program}: {why}")]
    Start {
        /// The program.
        program: String,
        /// Why.
        why: String,
    },
}

impl Error {
    /// The request was cancelled, or the text changed while the server
    /// worked on it: nothing to tell the user.
    pub fn is_stale(&self) -> bool {
        matches!(self, Error::Server(e)
            if e.code == rpc::REQUEST_CANCELLED || e.code == rpc::CONTENT_MODIFIED)
    }
}
