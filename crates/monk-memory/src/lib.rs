//! Long-term memory (docs/adr/0029, docs/memory.md): curated notes from
//! one or more vaults, promoted into a Relate store shared by the user's
//! vaults with their provenance, recalled read-only across vaults, and
//! optionally backed up to Neo4j.
//!
//! - [`MemoryStore`]: the store, `<data dir>/memory/graph` by default.
//! - [`promote`]: scope → note ids → rows → one transaction into the store.
//! - [`recall`]: read-only queries with a row cap and a timeout.
//! - [`backup`]: `relate push` into Neo4j; [`restore`]: `relate pull` back,
//!   and `relate clone` snapshots (restored the same way).
//! - [`schedule`]: `[memory] backup_every_hours`, and snapshot retention.
//! - [`suggest`]: notes that look ready to promote, for the user to pick.
//! - [`env`](mod@env): where Neo4j is, and whether Monk may talk to it
//!   (loopback, or another machine over TLS).
//! - [`QueryApi`]: Neo4j's HTTP Query API v2, the transport `relate push`
//!   uses too.

pub mod backup;
pub mod env;
mod error;
pub mod promote;
mod query_api;
pub mod recall;
pub mod restore;
pub mod schedule;
mod store;
pub mod suggest;

pub use env::{Neo4jEnv, PasswordSource, keychain_account};
pub use error::MemoryError;
pub use query_api::{QueryApi, Rows};
pub use store::{MemoryStore, VaultStatus, status};
