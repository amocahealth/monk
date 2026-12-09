//! The Monk agent (docs/agent.md): Claude on the Messages API, over raw
//! HTTPS, in a loop Monk owns so that every write stops for approval.
//!
//! - [`Client`]: `POST /v1/messages`, streamed (SSE), retried on rate
//!   limits, overload and dropped connections.
//! - [`Tools`]: read tools that run at once; write tools that return a
//!   [`Proposal`].
//! - [`approval`]: the decision, its record in `.monk/agent/approvals.jsonl`,
//!   and the write through `monk-vault`'s checked paths.
//! - [`Agent`]: sessions, the tool loop, refusals.
//! - [`mcp`]: the same tools for other agents; their writes wait in
//!   [`pending`] for review.

mod agent;
pub mod approval;
mod client;
mod credentials;
mod error;
pub mod eval;
pub mod mcp;
pub mod pending;
pub mod sse;
pub mod tools;

pub use agent::{Agent, BETAS, Display, Ending, SYSTEM, Session, Turn, echoable};
pub use approval::{Approver, Decision, Proposal, RejectAll};
pub use client::{API_VERSION, Client, DEFAULT_BASE_URL};
pub use credentials::Credentials;
pub use error::AgentError;
pub use sse::{Events, Message, Quiet};
pub use tools::{Outcome, Tools};
