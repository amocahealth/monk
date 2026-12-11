//! Long-term memory (docs/adr/0003, docs/memory.md): curated notes from
//! one or more vaults, promoted into a local Neo4j with their provenance,
//! and recalled read-only across vaults.
//!
//! - [`env`](mod@env): where Neo4j is and who may talk to it (loopback only unless
//!   `[memory] allow_remote`).
//! - [`QueryApi`]: Neo4j's HTTP Query API v2, the transport `relate push`
//!   uses too.
//! - [`promote`]: scope → note ids → a staging graph → `relate push`.
//! - [`recall`]: read-only queries with a row cap and a timeout.

pub mod env;
mod error;
pub mod promote;
mod query_api;
pub mod recall;

pub use env::Neo4jEnv;
pub use error::MemoryError;
pub use query_api::{QueryApi, Rows};
