//! `monk ask` and `monk chat`: the agent in a terminal. Approvals are
//! asked on the terminal; without one, every write is rejected.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use anyhow::{Context, Result};
use monk_agent::{Agent, Approver, Decision, Display, Ending, Events, Proposal, RejectAll, Tools};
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
            Proposal::Plan {
                summary,
                ops,
                patches,
                reason,
                ..
            } => {
                eprintln!("Claude proposes: {} ({})", safe(summary), safe(reason));
                for line in monk_agent::approval::describe_plan(ops, patches).lines() {
                    match line.chars().next() {
                        Some('+') if !line.starts_with("+++") => {
                            eprintln!("\x1b[32m{}\x1b[0m", safe(line))
                        }
                        Some('-') if !line.starts_with("---") => {
                            eprintln!("\x1b[31m{}\x1b[0m", safe(line))
                        }
                        _ => eprintln!("{}", safe(line)),
                    }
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
        let editable = !matches!(p, Proposal::Remember { .. } | Proposal::Plan { .. });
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
        Proposal::Remember { .. } | Proposal::Plan { .. } => unreachable!("not editable"),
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
    let approver: Box<dyn Approver> = if std::io::stdin().is_terminal() {
        Box::new(Ask)
    } else {
        Box::new(RejectAll("no terminal to approve on".into()))
    };
    build_with(root, relate, approver)
}

fn build_with(root: &Path, relate: &Relate, approver: Box<dyn Approver>) -> Result<Agent> {
    let cfg = Config::load(root)?;
    let (client, _) = monk_agent::connect(&cfg.agent)?;
    let tools = tools(root, relate, &cfg)?;
    Ok(Agent::new(
        client,
        cfg.agent,
        tools,
        relate.clone(),
        approver,
    ))
}

/// The agent's tools over an up-to-date graph: indexed and embedded first,
/// with long-term memory and semantic search when they are set up.
fn tools(root: &Path, relate: &Relate, cfg: &Config) -> Result<Tools> {
    let memory = monk_memory::MemoryStore::reader(
        &cfg.graph.relate_bin,
        &cfg.memory_store_path(),
        cfg.memory.timeout_secs,
    );
    let vault = Vault::open(root)?;
    let outcome = monk_graph::index_vault(&vault, relate, crate::LOCK_RETRIES)?;
    let mut tools = Tools::new(
        vault,
        relate.clone(),
        cfg.agent.query_timeout_secs,
        cfg.agent.query_rows,
        memory,
    );
    if let Ok(embedder) = crate::semantic::open(root, cfg)
        && crate::semantic::sync(root, cfg, relate, &outcome.notes, embedder.as_ref()).is_ok()
    {
        tools = tools.with_embedder(embedder);
    }
    Ok(tools)
}

/// `monk mcp`: serve the tools on stdin/stdout until the client closes.
/// Nothing but protocol messages goes to stdout; problems go to stderr.
pub(crate) fn mcp(root: &Path, relate: &Relate) -> Result<()> {
    let cfg = Config::load(root)?;
    // Missions too: follow one, and queue its delivery (docs/missions.md).
    let tools = tools(root, relate, &cfg)?.with_extension(Box::new(
        monk_mission::mcp::McpMissions::new(root, cfg.clone()),
    ));
    let (root, relate, mut cfg) = (root.to_path_buf(), relate.clone(), cfg);
    // Before each call: index what changed since, so reads see the vault
    // as it is now.
    let refresh = move |t: &mut Tools| {
        t.refresh();
        crate::semantic::reload(&root, &mut cfg, &mut t.embedder);
        match monk_graph::index_vault(&t.vault, &relate, crate::LOCK_RETRIES) {
            Ok(outcome) => {
                if let Some(e) = &t.embedder
                    && let Err(err) =
                        crate::semantic::sync(&root, &cfg, &relate, &outcome.notes, e.as_ref())
                {
                    eprintln!("monk mcp: embedding failed: {err:#}");
                }
            }
            Err(e) => eprintln!("monk mcp: index failed, answering from the last one: {e}"),
        }
    };
    eprintln!(
        "monk mcp: serving {} on stdio (MCP {} and {})",
        tools.vault.root().display(),
        monk_agent::mcp::MODERN,
        monk_agent::mcp::LEGACY.join(", ")
    );
    monk_agent::mcp::Server::new(tools, Box::new(refresh))
        .run(std::io::stdin().lock(), std::io::stdout().lock())?;
    Ok(())
}

/// `monk proposals`: what MCP clients asked to write. With `review`, each is
/// shown and decided like a chat approval.
pub(crate) fn proposals(root: &Path, relate: &Relate, review: bool) -> Result<()> {
    let queue = monk_agent::pending::list(root)?;
    if queue.is_empty() {
        println!("no proposals waiting");
        return Ok(());
    }
    if !review {
        for p in &queue {
            let what = p
                .input
                .get("path")
                .or_else(|| p.input.get("note"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("working memory");
            let from = if p.client.is_empty() {
                String::new()
            } else {
                format!(" from {}", safe(&p.client))
            };
            println!("{}  {}  {} {}{from}", p.id, p.at, p.tool, safe(what));
        }
        println!(
            "{} waiting; review them with `monk proposals review`",
            queue.len()
        );
        return Ok(());
    }
    anyhow::ensure!(
        std::io::stdin().is_terminal(),
        "monk proposals review asks on the terminal; run it in one"
    );
    let cfg = Config::load(root)?;
    let mut tools = tools(root, relate, &cfg)?;
    for (p, r) in monk_agent::pending::review(&mut tools, relate, &mut Ask)? {
        match r {
            monk_agent::pending::Reviewed::Settled(text) => {
                println!("{}: {}", p.id, safe(&text));
            }
            monk_agent::pending::Reviewed::Stale(why) => {
                println!("{}: dropped, it no longer applies: {}", p.id, safe(&why));
            }
        }
    }
    Ok(())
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

pub(crate) fn ask(root: &Path, relate: &Relate, question: &str, thinking: bool) -> Result<()> {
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

pub(crate) fn chat(root: &Path, relate: &Relate, thinking: bool) -> Result<()> {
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

/// `monk doctor`'s agent line: the server `[agent]` names, and where its
/// credentials come from.
pub(crate) fn doctor_line(cfg: &Config) -> (bool, String) {
    match monk_agent::connect(&cfg.agent) {
        Ok((client, source)) => (
            true,
            format!(
                "{} at {}, {} (model {})",
                if cfg.agent.is_local() {
                    "local server"
                } else {
                    "Claude API"
                },
                client.base_url(),
                source.describe(),
                cfg.agent.model
            ),
        ),
        Err(e) => (false, e.to_string()),
    }
}

/// `monk eval`: ask the eval set's questions and score the answers. Every
/// proposed write is rejected. Results go to `.monk/agent/evals/`.
pub(crate) fn eval(
    root: &Path,
    relate: &Relate,
    set: Option<&Path>,
    only: Option<&str>,
) -> Result<()> {
    use monk_agent::eval::{self, EvalSet};
    let text = match set {
        Some(p) => {
            std::fs::read_to_string(p).with_context(|| format!("cannot read {}", p.display()))?
        }
        None => eval::BUILTIN.to_owned(),
    };
    let set = EvalSet::parse(&text).context("not an eval set")?;
    if let Some(o) = only {
        anyhow::ensure!(
            set.cases.iter().any(|c| c.id == o),
            "no case {o:?} in the set"
        );
    }
    if !set.vault.is_empty() && set.vault.ends_with("examples/vault") {
        eprintln!("note: these questions are about examples/vault; run on a copy of it");
    }
    let mut agent = build_with(
        root,
        relate,
        Box::new(RejectAll("evals never write".into())),
    )?;
    let notes = Vault::open(root)?.scan()?.notes;
    let scores = eval::run(&mut agent, &set, only, &notes, &mut |case, answer, s| {
        if let Some(e) = &s.error {
            println!("FAIL {:<18} 0.00  error: {}", case.id, safe(e));
            return;
        }
        println!(
            "{} {:<18} {:.2}{}{}",
            if s.passed { "pass" } else { "FAIL" },
            case.id,
            s.score,
            if s.missing.is_empty() {
                String::new()
            } else {
                format!("  missing: {}", s.missing.join(", "))
            },
            if s.cited.is_empty() {
                "  cites none of the expected notes".to_owned()
            } else {
                String::new()
            },
        );
        if !s.unused.is_empty() {
            println!("      never called: {}", s.unused.join(", "));
        }
        if !s.passed {
            let short: String = answer.chars().take(300).collect();
            println!("      {}", safe(&short.replace('\n', " ")));
        }
    })?;
    let (passed, mean) = eval::summary(&scores);
    println!("{passed}/{} passed, mean score {mean:.2}", scores.len());
    let cfg = Config::load(root)?;
    let dir = root.join(monk_graph::working::AGENT_DIR).join("evals");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("{}.json", chrono_stamp()));
    std::fs::write(
        &file,
        serde_json::to_vec_pretty(&serde_json::json!({
            "model": cfg.agent.model, "effort": cfg.agent.effort,
            "passed": passed, "cases": scores.len(), "mean": mean, "scores": scores,
        }))?,
    )?;
    println!("saved {}", file.display());
    Ok(())
}

fn chrono_stamp() -> String {
    chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string()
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
