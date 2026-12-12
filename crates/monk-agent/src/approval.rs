//! Writes the agent proposes, the user's decision, and the record of it.
//!
//! Nothing the agent proposes reaches the vault or the graph without a
//! decision, and every decision is appended to
//! `.monk/agent/approvals.jsonl` before anything is written.

use std::path::Path;

use monk_graph::Relate;
use monk_graph::working::{self, MemoryRecord};
use monk_vault::{Applied, FileOp, Patch, Vault};
use serde_json::json;

use crate::AgentError;

/// Times a graph write is retried while another process holds the store.
const LOCK_RETRIES: u32 = 3;

/// A write the agent asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Proposal {
    /// Change a note; `patch` holds the hunks to show.
    Edit {
        /// The change.
        patch: Patch,
        /// Why, in the model's words.
        reason: String,
    },
    /// Create a note (never over an existing file).
    Create {
        /// Vault-relative path of the new note.
        path: String,
        /// The note's whole text.
        content: String,
        /// Why, in the model's words.
        reason: String,
    },
    /// Add to working memory.
    Remember {
        /// What to remember.
        record: MemoryRecord,
    },
    /// Change several files at once, as one decision: moves and trashes
    /// (`ops`, first) and note patches (`patches`, after the moves, so a
    /// patch to a moved note carries its new path). Renames that keep links
    /// true and Cypher writes mapped to file edits (docs/adr/0034).
    Plan {
        /// The tool that planned it.
        tool: &'static str,
        /// One line saying what it does.
        summary: String,
        /// File operations, applied first.
        ops: Vec<FileOp>,
        /// Note changes, applied after the ops.
        patches: Vec<Patch>,
        /// Why, in the model's words.
        reason: String,
    },
}

impl Proposal {
    /// The tool that proposed it.
    pub fn tool(&self) -> &'static str {
        match self {
            Proposal::Edit { .. } => "propose_edit",
            Proposal::Create { .. } => "create_note",
            Proposal::Remember { .. } => "remember",
            Proposal::Plan { tool, .. } => tool,
        }
    }

    /// The file it writes, or `working memory`.
    pub fn target(&self) -> &str {
        match self {
            Proposal::Edit { patch, .. } => &patch.path,
            Proposal::Create { path, .. } => path,
            Proposal::Remember { .. } => "working memory",
            Proposal::Plan { summary, .. } => summary,
        }
    }
}

/// A plan as plain text: one line per file operation, then each patch's
/// hunks under its path, `+` and `-` marking lines.
pub fn describe_plan(ops: &[FileOp], patches: &[Patch]) -> String {
    use monk_vault::diff::DiffLine;
    let mut out = String::new();
    for op in ops {
        let line = match op {
            FileOp::Move { from, to, .. } => format!("move {from} -> {to}"),
            FileOp::Trash { path, .. } => format!("move {path} to the trash"),
            FileOp::Restore { trashed, to, .. } => format!("restore {trashed} -> {to}"),
            FileOp::Put {
                path, base_hash, ..
            } => match base_hash {
                Some(_) => format!("replace {path}"),
                None => format!("create {path}"),
            },
        };
        out.push_str(&line);
        out.push('\n');
    }
    for p in patches {
        out.push_str(&format!("--- {}\n", p.path));
        for h in &p.hunks {
            out.push_str(&format!(
                "@@ -{},{} +{},{} @@\n",
                h.old_start, h.old_len, h.new_start, h.new_len
            ));
            for l in &h.lines {
                let (mark, t) = match l {
                    DiffLine::Context(t) => (' ', t),
                    DiffLine::Removed(t) => ('-', t),
                    DiffLine::Added(t) => ('+', t),
                };
                out.push(mark);
                out.push_str(t);
                out.push('\n');
            }
        }
    }
    out
}

/// The vault path a file op changes: where it writes, or what it removes.
pub fn op_path(op: &FileOp) -> &str {
    match op {
        FileOp::Move { to, .. } => to,
        FileOp::Trash { path, .. } | FileOp::Put { path, .. } => path,
        FileOp::Restore { to, .. } => to,
    }
}

/// The user's answer to a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Carry it out as proposed.
    Approve,
    /// Approve with this text instead (the note's whole new text).
    Edited(String),
    /// Reject; the reason goes back to the model.
    Reject(String),
}

/// Who decides: the terminal, the app, a test.
pub trait Approver {
    /// Decide on `proposal`.
    fn decide(&mut self, proposal: &Proposal) -> Decision;
}

/// Rejects everything: for runs with no one to ask.
pub struct RejectAll(pub String);

impl Approver for RejectAll {
    fn decide(&mut self, _: &Proposal) -> Decision {
        Decision::Reject(self.0.clone())
    }
}

/// Record `decision` on `proposal`, then carry it out. Returns the text for
/// the tool result.
pub fn settle(
    vault: &Vault,
    graph: &Relate,
    session: &str,
    proposal: &Proposal,
    decision: &Decision,
) -> Result<String, AgentError> {
    let root = vault.root();
    let (verdict, reason) = match decision {
        Decision::Approve => ("approved", None),
        Decision::Edited(_) => ("edited", None),
        Decision::Reject(r) => ("rejected", Some(r.as_str())),
    };
    let base_hash = match proposal {
        Proposal::Edit { patch, .. } => Some(json!(patch.base_hash)),
        Proposal::Plan { ops, patches, .. } => Some(json!({
            "ops": ops.iter().map(op_path).collect::<Vec<_>>(),
            "patches": patches
                .iter()
                .map(|p| json!({"path": p.path, "base_hash": p.base_hash}))
                .collect::<Vec<_>>(),
        })),
        _ => None,
    };
    log(
        root,
        &json!({
            "at": now(),
            "session": session,
            "tool": proposal.tool(),
            "target": proposal.target(),
            "decision": verdict,
            "reason": reason,
            "base_hash": base_hash,
        }),
    )?;
    if let Decision::Reject(r) = decision {
        return Ok(if r.trim().is_empty() {
            "The user rejected this proposal.".to_owned()
        } else {
            format!("The user rejected this proposal: {r}")
        });
    }
    let edited = match decision {
        Decision::Edited(t) => Some(t.clone()),
        _ => None,
    };
    match proposal {
        Proposal::Edit { patch, .. } => {
            let patch = match edited {
                Some(text) => Patch {
                    new_text: text,
                    ..patch.clone()
                },
                None => patch.clone(),
            };
            match vault.apply_patch(&patch)? {
                Applied::Written => Ok(format!(
                    "Applied to {} (the earlier version is in its history).{}",
                    patch.path,
                    reindex(vault, graph)
                )),
                Applied::Skipped(why) => Ok(format!("Not applied: {why}. Read the note again.")),
            }
        }
        Proposal::Create { path, content, .. } => {
            let content = edited.unwrap_or_else(|| content.clone());
            let op = FileOp::Put {
                path: path.clone(),
                base_hash: None,
                content: content.into_bytes(),
            };
            match vault.apply_op(&op)? {
                Applied::Written => Ok(format!("Created {path}.{}", reindex(vault, graph))),
                Applied::Skipped(why) => Ok(format!("Not created: {why}.")),
            }
        }
        Proposal::Plan { ops, patches, .. } => {
            if edited.is_some() {
                return Ok(
                    "Not applied: a change to several files cannot be edited as one \
                           text; approve or reject it."
                        .to_owned(),
                );
            }
            let mut done = 0;
            let mut skipped = Vec::new();
            for op in ops {
                match vault.apply_op(op)? {
                    Applied::Written => done += 1,
                    Applied::Skipped(why) => skipped.push(format!("{}: {why}", op_path(op))),
                }
            }
            for patch in patches {
                match vault.apply_patch(patch)? {
                    Applied::Written => done += 1,
                    Applied::Skipped(why) => skipped.push(format!("{}: {why}", patch.path)),
                }
            }
            let mut out = format!("Applied {done} change(s).");
            if !skipped.is_empty() {
                out.push_str(&format!(" Not applied: {}.", skipped.join("; ")));
            }
            out.push_str(&reindex(vault, graph));
            Ok(out)
        }
        Proposal::Remember { record } => {
            let mut record = record.clone();
            record.session = Some(session.to_owned());
            record.at = now();
            with_retry(|| working::remember(graph, root, &record))?;
            Ok(format!(
                "Remembered {} entit(ies) and {} observation(s).",
                record.entities.len(),
                record.observations.len()
            ))
        }
    }
}

/// Bring the graph up to date after a write. The write stands either way,
/// so a failure here is reported, not raised.
fn reindex(vault: &Vault, graph: &Relate) -> String {
    match monk_graph::index_vault(vault, graph, LOCK_RETRIES) {
        Ok(_) => String::new(),
        Err(e) => format!(" The graph was not updated ({e}); `monk index` will catch up."),
    }
}

/// Retry a graph write a few times while another process holds the store.
pub(crate) fn with_retry(
    mut f: impl FnMut() -> Result<(), monk_graph::GraphError>,
) -> Result<(), AgentError> {
    let mut attempt = 0;
    loop {
        match f() {
            Err(e) if e.is_retryable() && attempt < LOCK_RETRIES => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(250 * u64::from(attempt)));
            }
            r => return r.map_err(Into::into),
        }
    }
}

pub(crate) fn log(root: &Path, line: &serde_json::Value) -> Result<(), AgentError> {
    working::append_line(&root.join(working::AGENT_DIR).join("approvals.jsonl"), line)?;
    Ok(())
}

pub(crate) fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}
