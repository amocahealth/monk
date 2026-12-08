//! `monk ask` and `monk chat`: the agent in a terminal. Approvals are
//! asked on the terminal; without one, every write is rejected.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use monk_agent::{
    Agent, Approver, Client, Credentials, Decision, Display, Ending, Events, Proposal, RejectAll,
    Tools,
};
use monk_core::Config;
use monk_graph::Relate;
use monk_vault::Vault;
use monk_vault::diff::DiffLine;
use serde_json::Value;

/// Text from the model or a note, made safe for a terminal: control
/// characters other than newline and tab (an escape sequence could hide or
/// rewrite what the approval prompt shows) are printed escaped.
fn safe(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return s.into();
    }
    s.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
        })
        .collect::<String>()
        .into()
}

struct Terminal {
    thinking: bool,
    in_thought: bool,
}

impl Events for Terminal {
    fn text(&mut self, t: &str) {
        if self.in_thought {
            eprintln!();
            self.in_thought = false;
        }
        print!("{}", safe(t));
        let _ = std::io::stdout().flush();
    }
    fn thinking(&mut self, t: &str) {
        if self.thinking {
            if !self.in_thought {
                eprint!("\x1b[2m· ");
                self.in_thought = true;
            }
            eprint!("{}", safe(t));
            eprint!("\x1b[0m");
        }
    }
    fn fallback(&mut self, from: &str, to: &str) {
        eprintln!("\n({} declined; {} continues)", safe(from), safe(to));
    }
}

impl Display for Terminal {
    fn tool(&mut self, name: &str, input: &Value) {
        let mut shown = input.to_string();
        if shown.len() > 100 {
            shown = format!("{}…", shown.chars().take(100).collect::<String>());
        }
        eprintln!("\x1b[2m→ {} {}\x1b[0m", safe(name), safe(&shown));
    }
}

/// Shows a proposal and reads a choice from the terminal.
struct Ask;

impl Approver for Ask {
    fn decide(&mut self, p: &Proposal) -> Decision {
        eprintln!();
        match p {
            Proposal::Edit { patch, reason } => {
                eprintln!(
                    "Claude proposes an edit to {}: {}",
                    safe(&patch.path),
                    safe(reason)
                );
                for h in &patch.hunks {
                    eprintln!(
                        "@@ -{},{} +{},{} @@",
                        h.old_start, h.old_len, h.new_start, h.new_len
                    );
                    for l in &h.lines {
                        match l {
                            DiffLine::Context(t) => eprintln!(" {}", safe(t)),
                            DiffLine::Removed(t) => eprintln!("\x1b[31m-{}\x1b[0m", safe(t)),
                            DiffLine::Added(t) => eprintln!("\x1b[32m+{}\x1b[0m", safe(t)),
                        }
                    }
                }
            }
            Proposal::Create {
                path,
                content,
                reason,
            } => {
                eprintln!(
                    "Claude proposes a new note {}: {}",
                    safe(path),
                    safe(reason)
                );
                for l in content.lines() {
                    eprintln!("\x1b[32m+{}\x1b[0m", safe(l));
                }
            }
            Proposal::Remember { record } => {
                eprintln!("Claude wants to remember:");
                for e in &record.entities {
                    eprintln!("  {} ({})", safe(&e.name), safe(&e.kind));
                }
                for (n, k) in &record.mentions {
                    eprintln!("  [[{}]] mentions {}", safe(n), safe(k));
                }
                for o in &record.observations {
                    eprintln!(
                        "  \"{}\" about {} from {}",
                        safe(&o.text),
                        safe(&o.about.join(", ")),
                        safe(&o.note_ids.join(", "))
                    );
                }
            }
        }
        let editable = !matches!(p, Proposal::Remember { .. });
        loop {
            eprint!(
                "{} ",
                if editable {
                    "[a]pprove, [e]dit, [r]eject?"
                } else {
                    "[a]pprove, [r]eject?"
                }
            );
            let mut line = String::new();
            if std::io::stdin().lock().read_line(&mut line).unwrap_or(0) == 0 {
                return Decision::Reject("no answer".into());
            }
            match line.trim() {
                "a" | "y" | "approve" => return Decision::Approve,
                "e" | "edit" if editable => match edit(p) {
                    Ok(text) => return Decision::Edited(text),
                    Err(e) => eprintln!("cannot edit: {e:#}"),
                },
                "r" | "n" | "reject" => {
                    eprint!("reason (optional, goes back to Claude): ");
                    let mut why = String::new();
                    let _ = std::io::stdin().lock().read_line(&mut why);
                    return Decision::Reject(why.trim().to_owned());
                }
                _ => {}
            }
        }
    }
}

/// Open the proposed text in `$EDITOR`; return what was saved.
fn edit(p: &Proposal) -> Result<String> {
    let text = match p {
        Proposal::Edit { patch, .. } => patch.new_text.clone(),
        Proposal::Create { content, .. } => content.clone(),
        Proposal::Remember { .. } => unreachable!("not editable"),
    };
    let file = tempfile::Builder::new().suffix(".md").tempfile()?;
    std::fs::write(file.path(), text)?;
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| "vi".into());
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("{editor} \"$1\""))
        .arg("sh")
        .arg(file.path())
        .status()
        .with_context(|| format!("cannot run {editor}"))?;
    anyhow::ensure!(status.success(), "{editor} exited with {status}");
    Ok(std::fs::read_to_string(file.path())?)
}

fn build(root: &Path, relate: &Relate) -> Result<Agent> {
    let cfg = Config::load(root)?;
    let creds = Credentials::resolve()?;
    let client = Client::new(creds, None)?;
    let memory = if cfg.neo4j.enabled {
        monk_memory::Neo4jEnv::load(&cfg.neo4j_env_path(root))
            .ok()
            .filter(|env| env.check_local(cfg.memory.allow_remote).is_ok())
            .and_then(|env| {
                monk_memory::QueryApi::new(&env, Duration::from_secs(cfg.memory.timeout_secs)).ok()
            })
    } else {
        None
    };
    let tools = Tools::new(
        Vault::open(root)?,
        relate.clone(),
        cfg.agent.query_timeout_secs,
        cfg.agent.query_rows,
        memory,
    );
    let approver: Box<dyn Approver> = if std::io::stdin().is_terminal() {
        Box::new(Ask)
    } else {
        Box::new(RejectAll("no terminal to approve on".into()))
    };
    Ok(Agent::new(
        client,
        cfg.agent,
        tools,
        relate.clone(),
        approver,
    ))
}

fn finish(turn: &monk_agent::Turn) {
    println!();
    match &turn.ending {
        Ending::Answered => {}
        Ending::Refused { category } => eprintln!(
            "Claude declined this request{}.",
            category
                .as_deref()
                .map(|c| format!(" ({c})"))
                .unwrap_or_default()
        ),
        Ending::Truncated => eprintln!("(the answer hit [agent] max_tokens and was cut off)"),
        Ending::OutOfSteps => {
            eprintln!("(stopped after [agent] max_steps tool rounds without an answer)")
        }
    }
}

pub fn ask(root: &Path, relate: &Relate, question: &str, thinking: bool) -> Result<()> {
    let mut agent = build(root, relate)?;
    let mut session = agent.start(question)?;
    let mut term = Terminal {
        thinking,
        in_thought: false,
    };
    let turn = agent.ask(&mut session, question, &mut term)?;
    finish(&turn);
    Ok(())
}

pub fn chat(root: &Path, relate: &Relate, thinking: bool) -> Result<()> {
    let mut agent = build(root, relate)?;
    let mut session = None;
    let mut term = Terminal {
        thinking,
        in_thought: false,
    };
    eprintln!("monk chat: ask about your notes. Empty line or Ctrl-D ends.");
    loop {
        eprint!("\n> ");
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line)? == 0 {
            break;
        }
        let q = line.trim();
        if q.is_empty() || q == "/exit" {
            break;
        }
        let s = match &mut session {
            Some(s) => s,
            None => session.insert(agent.start(q)?),
        };
        match agent.ask(s, q, &mut term) {
            Ok(turn) => finish(&turn),
            Err(e) => eprintln!("\nerror: {e}"),
        }
    }
    if let Some(s) = &session {
        eprintln!("transcript: {}", s.path().display());
    }
    Ok(())
}

/// `monk doctor`'s Claude line.
pub fn doctor_line() -> (bool, String) {
    match Credentials::resolve() {
        Ok(c) => (true, format!("credentials found ({})", c.describe())),
        Err(e) => (false, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::safe;

    #[test]
    fn escapes_hide_nothing() {
        assert_eq!(safe("plain\ttext\n"), "plain\ttext\n");
        assert_eq!(safe("a\x1b[2Kb\rc"), "a\\u{1b}[2Kb\\rc");
    }
}
