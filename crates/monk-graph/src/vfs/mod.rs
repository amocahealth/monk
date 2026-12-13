//! The vault as a live, writable graph (docs/adr/0034, docs/vfs.md).
//!
//! - [`live`]: the parsed vault kept in memory, and each change projected
//!   into the harness graph one file at a time.
//! - [`writeback`]: a Cypher write run in a transaction that is always
//!   rolled back, and its effect read back as a [`Delta`];
//! - [`roundtrip`]: the closed table that turns a delta into reviewed file
//!   edits, or refuses what does not round-trip to Markdown.

pub mod live;
pub mod roundtrip;
pub mod writeback;

pub use live::{LiveOutcome, LiveVault};
pub use roundtrip::{Refusal, WritePlan};
pub use writeback::{Delta, WriteError, capture, plan_write};
