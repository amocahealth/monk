//! Missions (docs/missions.md, docs/adr/0033): long jobs such as a novel,
//! a screenplay or a university course, done by many sub-agents over hours.
//!
//! A mission lives in `<vault>/.monk/missions/<id>/`: its own Relate store
//! (`graph/`), which is both the task board and the memory the sub-agents
//! share, an event log and the sub-agents' transcripts. Nothing in it is
//! the vault: finished pieces reach the vault only as proposals the user
//! reviews ([`deliver`]).
//!
//! - [`template`]: what kind of mission: roles, task kinds, review rules.
//! - [`mission`]: create (seeded from composable packs), open, list, status.
//! - [`plan`]: the planner's task graph, checked, shown, approved.
//! - [`run`]: the scheduler: ready tasks to role sub-agents in parallel,
//!   reviews and revisions, the token budget, resuming.
//! - [`context`]: the memory put in front of each sub-agent.
//! - [`tools`]: the tools sub-agents use on that memory.
//! - [`deliver`]: finished pieces to pending `create_note` proposals.

pub mod context;
pub mod deliver;
mod error;
pub mod mcp;
pub mod mission;
pub mod plan;
pub mod run;
pub mod schema;
pub mod template;
pub mod tools;

pub use error::MissionError;
pub use mission::{Mission, MissionInfo, NewMission, Paths};
pub use template::Template;

use monk_graph::{GraphError, Params, Relate};

/// Run `statements` as one transaction, retried while another writer
/// holds the store (a conflict) for up to about ten seconds.
pub(crate) fn write(
    relate: &Relate,
    statements: &[&str],
    params: &Params,
) -> Result<(), GraphError> {
    let mut attempt = 0u64;
    loop {
        match relate.transaction(statements, params) {
            Err(e) if e.is_retryable() && attempt < 12 => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(150 * attempt));
            }
            r => return r,
        }
    }
}

/// Now, as Monk writes times in a mission (RFC 3339, UTC, seconds).
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// `text` as a key or file-safe slug: lower-case letters, digits and `-`.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn slugs() {
        assert_eq!(
            super::slug("The Lighthouse Archive!"),
            "the-lighthouse-archive"
        );
        assert_eq!(super::slug("  Calculus I: limits "), "calculus-i-limits");
        assert_eq!(super::slug("Ünïcode"), "n-code");
    }
}
