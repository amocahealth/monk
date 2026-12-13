//! Proposals waiting for review: writes asked for where nobody can approve
//! them on the spot (over MCP). Each is one JSON file in
//! `.monk/agent/pending/` holding the tool call, not its result: the
//! proposal is rebuilt against the vault as it is when the user reviews it,
//! so what they approve is what gets written.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use monk_graph::Relate;
use monk_graph::working::AGENT_DIR;

use crate::AgentError;
use crate::approval::{self, Approver};
use crate::tools::{Outcome, Tools};

/// A queued write tool call.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    /// Its id, which sorts in the order the calls came.
    pub id: String,
    /// The write tool called.
    pub tool: String,
    /// The call's input.
    pub input: Value,
    /// When it was asked for (RFC 3339).
    pub at: String,
    /// Who asked: the MCP client's name, when it gave one.
    pub client: String,
}

/// A queued call's time (UTC, RFC 3339) as a report writes times: local,
/// `YYYY-MM-DDTHH:MM:SS`. `None` when it does not parse.
fn local_time(at: &str) -> Option<String> {
    let t = chrono::DateTime::parse_from_rfc3339(at).ok()?;
    Some(
        t.with_timezone(&chrono::Local)
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string(),
    )
}

fn dir(root: &Path) -> PathBuf {
    root.join(AGENT_DIR).join("pending")
}

/// Queue a write tool call. Returns its id, which sorts in the order the
/// calls came: the time in nanoseconds, then a digest that keeps two calls
/// in the same instant apart.
pub fn save(root: &Path, tool: &str, input: &Value, client: &str) -> Result<String, AgentError> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let at = approval::now();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let digest =
        blake3::hash(format!("{nanos}\0{seq}\0{pid}\0{tool}\0{input}").as_bytes()).to_hex();
    let id = format!("p-{nanos:016x}-{}", &digest[..6]);
    let d = dir(root);
    fs::create_dir_all(&d)?;
    let body = json!({"id": id, "tool": tool, "input": input, "at": at, "client": client});
    let tmp = d.join(format!(".{id}.tmp"));
    fs::write(&tmp, serde_json::to_vec_pretty(&body)?)?;
    fs::rename(&tmp, d.join(format!("{id}.json")))?;
    Ok(id)
}

/// The queue, oldest first.
pub fn list(root: &Path) -> Result<Vec<Pending>, AgentError> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir(root)) else {
        return Ok(out);
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&fs::read(&p)?) else {
            continue;
        };
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        out.push(Pending {
            id: s("id"),
            tool: s("tool"),
            input: v["input"].clone(),
            at: s("at"),
            client: s("client"),
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Take a proposal off the queue.
pub fn remove(root: &Path, id: &str) -> Result<bool, AgentError> {
    if id.contains(['/', '\\', '.']) {
        return Ok(false);
    }
    match fs::remove_file(dir(root).join(format!("{id}.json"))) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// What became of one queued proposal.
#[derive(Debug, Clone, PartialEq)]
pub enum Reviewed {
    /// Decided; the text is what the approval log and the vault saw.
    Settled(String),
    /// It no longer applies (the note changed or is gone); dropped.
    Stale(String),
}

/// Rebuild each queued proposal, ask `approver`, and carry out the decision
/// through the same path as a chat approval (logged first, then written).
/// `graph` is the writable handle (working memory and reindexing).
pub fn review(
    tools: &mut Tools,
    graph: &Relate,
    approver: &mut dyn Approver,
) -> Result<Vec<(Pending, Reviewed)>, AgentError> {
    let root = tools.vault.root().to_path_buf();
    let mut out = Vec::new();
    for p in list(&root)? {
        tools.refresh();
        tools.asked_at = local_time(&p.at);
        let called = tools.call(&p.tool, &p.input);
        tools.asked_at = None;
        let reviewed = match called? {
            Outcome::Propose(proposal) => {
                let decision = approver.decide(&proposal);
                Reviewed::Settled(approval::settle(
                    &tools.vault,
                    graph,
                    &format!("mcp:{}", p.id),
                    &proposal,
                    &decision,
                )?)
            }
            Outcome::Failed(why) => Reviewed::Stale(why),
            // A write with nothing left to do (links already fixed, …)
            // says why in one line; anything longer is not a write.
            Outcome::Done(text) if !text.contains('\n') && text.len() <= 200 => {
                Reviewed::Stale(text)
            }
            Outcome::Done(_) => Reviewed::Stale(format!("{} is not a write", p.tool)),
        };
        if let Reviewed::Stale(why) = &reviewed {
            // Dropped without a decision: the log says so.
            approval::log(
                &root,
                &json!({
                    "at": approval::now(),
                    "session": format!("mcp:{}", p.id),
                    "tool": p.tool,
                    "target": p.input.get("path").or_else(|| p.input.get("note")),
                    "decision": "dropped",
                    "reason": why,
                }),
            )?;
        }
        remove(&root, &p.id)?;
        out.push((p, reviewed));
    }
    Ok(out)
}
