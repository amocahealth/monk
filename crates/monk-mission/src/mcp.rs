//! Missions over `monk mcp` (docs/missions.md): another agent (Claude Code,
//! an IDE) can follow a mission and queue its delivery. Approving a plan
//! and running it stay with the user (`monk mission plan --approve`,
//! `monk mission run`): they spend the token budget, so a client may not
//! start them.

use std::path::{Path, PathBuf};

use monk_agent::tools::tool;
use monk_agent::{AgentError, Outcome, ToolExtension};
use monk_core::Config;
use serde_json::{Value, json};

use crate::error::MissionError;
use crate::mission::{self, Mission};
use crate::{deliver, plan};

/// The mission tools a `monk mcp` client gets.
pub struct McpMissions {
    root: PathBuf,
    cfg: Config,
}

impl McpMissions {
    /// Missions of the vault at `root`.
    pub fn new(root: &Path, cfg: Config) -> McpMissions {
        McpMissions {
            root: root.to_path_buf(),
            cfg,
        }
    }

    fn open(&self, input: &Value) -> Result<Mission, MissionError> {
        let id = input["id"].as_str().unwrap_or_default().trim();
        mission::open(&self.root, &self.cfg, id)
    }

    fn run(&mut self, name: &str, input: &Value) -> Result<Outcome, MissionError> {
        Ok(match name {
            "mission_list" => {
                let mut out = String::new();
                for m in mission::list(&self.root, &self.cfg) {
                    match m {
                        Ok(i) => out.push_str(&format!(
                            "{} [{}] {} ({}): {} of {} tasks done\n",
                            i.id,
                            i.status,
                            i.title,
                            i.template,
                            i.tasks.get("done").copied().unwrap_or(0),
                            i.tasks
                                .iter()
                                .filter(|(s, _)| *s != "cancelled")
                                .map(|(_, n)| n)
                                .sum::<u64>(),
                        )),
                        Err((id, e)) => out.push_str(&format!("{id}: cannot be read: {e}\n")),
                    }
                }
                if out.is_empty() {
                    out = "No missions in this vault.".into();
                }
                Outcome::Done(out)
            }
            "mission_status" => Outcome::Done(status(&self.open(input)?)?),
            "mission_show" => {
                let key = input["key"].as_str().unwrap_or_default();
                Outcome::Done(self.open(input)?.show(key)?)
            }
            "mission_deliver" => {
                let m = self.open(input)?;
                let task = input["task"].as_str().filter(|t| !t.trim().is_empty());
                let out = deliver::deliver(&self.root, &m, task, false, false)?;
                let mut text = String::new();
                for d in &out {
                    if d.skipped.is_empty() {
                        text.push_str(&format!("queued {} ({})\n", d.path, d.pending));
                    } else {
                        text.push_str(&format!("skipped {}: {}\n", d.path, d.skipped));
                    }
                }
                if out.iter().any(|d| d.skipped.is_empty()) {
                    text.push_str(
                        "Nothing is written until the user approves them (`monk proposals review`).",
                    );
                } else if out.is_empty() {
                    text = "No finished piece is ready to deliver.".into();
                }
                Outcome::Done(text)
            }
            _ => return Ok(Outcome::Failed(format!("unknown tool {name}"))),
        })
    }
}

/// The tools' definitions, in a fixed order.
pub fn definitions() -> Vec<Value> {
    let s = json!({"type": "string"});
    vec![
        tool(
            "mission_list",
            "List the vault's missions (long multi-agent jobs: a book, a screenplay, a course): id, status, title, template and tasks done.",
            json!({}),
            &[],
        ),
        tool(
            "mission_status",
            "A mission's status: its goal, whether its plan is approved, tokens used of its budget, the task tree with each task's status, and the last events. Approving the plan and running it are the user's to do in Monk.",
            json!({"id": s}),
            &["id"],
        ),
        tool(
            "mission_show",
            "Read from a mission's memory: `key` is a task (`t3`), an artifact, an entity or a fact key, as mission_status shows them.",
            json!({"id": s, "key": s}),
            &["id", "key"],
        ),
        tool(
            "mission_deliver",
            "Queue a mission's finished pieces as new-note proposals for the user to review (`monk proposals review`); `task` (\"\" for all) names one. Pieces with open major issues, or already queued, are skipped. Nothing is written to the vault until the user approves.",
            json!({"id": s, "task": s}),
            &["id", "task"],
        ),
    ]
}

impl ToolExtension for McpMissions {
    fn definitions(&self) -> Vec<Value> {
        definitions()
    }

    fn call(&mut self, name: &str, input: &Value) -> Option<Result<Outcome, AgentError>> {
        if !name.starts_with("mission_") || !definitions().iter().any(|d| d["name"] == name) {
            return None;
        }
        Some(Ok(self
            .run(name, input)
            .unwrap_or_else(|e| Outcome::Failed(e.to_string()))))
    }
}

/// A mission's status as text: what `monk mission status` prints.
pub fn status(m: &Mission) -> Result<String, MissionError> {
    let i = m.info()?;
    let mut out = format!("{} ({}): {}\n", i.title, i.template, i.goal);
    out.push_str(&format!(
        "status: {}{}\n",
        i.status,
        if i.reason.is_empty() {
            String::new()
        } else {
            format!(" ({})", i.reason)
        }
    ));
    out.push_str(&format!(
        "plan: {}\n",
        i.plan_approved_at
            .as_deref()
            .map_or_else(|| "not approved".to_owned(), |a| format!("approved {a}"))
    ));
    out.push_str(&format!(
        "tokens: {} of {}\n",
        i.used_tokens, i.budget_tokens
    ));
    let counts: Vec<String> = i.tasks.iter().map(|(s, n)| format!("{n} {s}")).collect();
    out.push_str(&format!("tasks: {}\n\n", counts.join(", ")));
    out.push_str(&plan::tree(&plan::tasks(&m.reader())?));
    let events = m.events(5)?;
    if !events.is_empty() {
        out.push_str("\nlast events:\n");
        for e in events {
            out.push_str(&format!(
                "  {} {} {}\n",
                e["at"].as_str().unwrap_or(""),
                e["event"].as_str().unwrap_or(""),
                e["task"].as_str().unwrap_or("")
            ));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mission_tools_answer_their_own_names_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = McpMissions::new(dir.path(), Config::default());
        let names: Vec<String> = t
            .definitions()
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "mission_list",
                "mission_status",
                "mission_show",
                "mission_deliver"
            ]
        );
        assert!(t.call("search_notes", &json!({})).is_none());
        match t.call("mission_list", &json!({})).unwrap().unwrap() {
            Outcome::Done(text) => assert_eq!(text, "No missions in this vault."),
            other => panic!("{other:?}"),
        }
        match t
            .call("mission_status", &json!({"id": "nope"}))
            .unwrap()
            .unwrap()
        {
            Outcome::Failed(_) => {}
            other => panic!("{other:?}"),
        }
    }
}
