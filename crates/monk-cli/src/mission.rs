//! `monk mission`: long multi-agent jobs (docs/missions.md). Printing
//! only; the work is `monk_mission`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use monk_core::Config;
use monk_core::config::PROVIDER_ANTHROPIC;
use monk_graph::Relate;
use monk_mission::mission::{self, Mission, NewMission};
use monk_mission::run::{self, Env, Progress, RunOptions};
use monk_mission::{deliver, plan, template};

use crate::cli::MissionCmd;

pub(crate) fn run(root: &Path, relate: &Relate, action: MissionCmd) -> Result<()> {
    let cfg = Config::load(root)?;
    match action {
        MissionCmd::Templates => {
            for (name, description, own) in template::list(root) {
                println!(
                    "{name:<12} {description}{}",
                    if own { "  (this vault's)" } else { "" }
                );
            }
            Ok(())
        }
        MissionCmd::New {
            template,
            goal,
            title,
            brief,
            seed,
            budget_tokens,
        } => new(
            root,
            &cfg,
            template,
            goal.join(" "),
            title,
            brief,
            seed,
            budget_tokens,
        ),
        MissionCmd::List => {
            let all = mission::list(root, &cfg);
            if all.is_empty() {
                println!("No missions. Start one: monk mission new book \"…\"");
            }
            for m in all {
                match m {
                    Ok(i) => println!(
                        "{:<32} {:<10} {:<9} {}/{} tasks done  {}",
                        i.id,
                        i.template,
                        i.status,
                        i.tasks.get("done").copied().unwrap_or(0),
                        i.tasks
                            .iter()
                            .filter(|(s, _)| *s != "cancelled")
                            .map(|(_, n)| n)
                            .sum::<u64>(),
                        i.title
                    ),
                    Err((id, e)) => println!("{id:<32} cannot be read: {e}"),
                }
            }
            Ok(())
        }
        MissionCmd::Status { id } => {
            let id = match id {
                Some(id) => id,
                None => latest(root, &cfg)?,
            };
            status(&mission::open(root, &cfg, &id)?)
        }
        MissionCmd::Plan {
            id,
            approve,
            replan,
        } => {
            let m = mission::open(root, &cfg, &id)?;
            let has_plan = plan::tasks(&m.reader())?
                .iter()
                .any(|t| t.status != "cancelled");
            if replan || !has_plan {
                let env = env(root, relate, &cfg);
                eprintln!("Planning {} with the planner sub-agent…", m.id);
                let p = run::plan(&env, &m, replan)?;
                if !p.text.is_empty() {
                    println!("{}\n", p.text.trim());
                }
                println!("{} task(s), {} tokens.", p.tasks, p.tokens);
            }
            println!("{}", plan::tree(&plan::tasks(&m.reader())?));
            if approve {
                let n = plan::approve(&m)?;
                println!(
                    "Approved: {n} task(s). Start with: monk mission run {}",
                    m.id
                );
            } else {
                println!(
                    "Review the plan, then approve it: monk mission plan {} --approve (or --replan)",
                    m.id
                );
            }
            Ok(())
        }
        MissionCmd::Run {
            id,
            parallel,
            max_tasks,
            until,
        } => {
            let m = mission::open(root, &cfg, &id)?;
            let env = env(root, relate, &cfg);
            let opts = RunOptions {
                parallel: parallel.unwrap_or(0),
                max_tasks,
                until,
                ..RunOptions::default()
            };
            let s = run::run(&env, &m, &opts, &print_progress)?;
            println!(
                "\n{}: {} started, {} done, {} failed tries, {} tokens.{}",
                s.status,
                s.started,
                s.done,
                s.failed,
                s.tokens,
                if s.reason.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", s.reason)
                }
            );
            if s.status == "done" {
                println!("Queue the pieces for review: monk mission deliver {}", m.id);
            }
            Ok(())
        }
        MissionCmd::Show { id, key } => {
            print!("{}", mission::open(root, &cfg, &id)?.show(&key)?);
            Ok(())
        }
        MissionCmd::Deliver {
            id,
            task,
            again,
            force,
        } => {
            let m = mission::open(root, &cfg, &id)?;
            let out = deliver::deliver(root, &m, task.as_deref(), again, force)?;
            let queued = out.iter().filter(|d| !d.pending.is_empty()).count();
            for d in &out {
                if d.skipped.is_empty() {
                    println!("queued   {}  ({})", d.path, d.pending);
                } else {
                    println!("skipped  {}: {}", d.task, d.skipped);
                }
            }
            if queued > 0 {
                println!("\n{queued} note(s) wait for you: monk proposals review");
            }
            Ok(())
        }
        MissionCmd::Pack { id, out, force } => {
            let m = mission::open(root, &cfg, &id)?;
            let report = m.export(&out, force)?;
            println!(
                "{}: {} nodes, {} relationships, packs: {}",
                out.display(),
                report.nodes,
                report.edges,
                report
                    .packs
                    .iter()
                    .map(|p| p.label())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn new(
    root: &Path,
    cfg: &Config,
    template: String,
    goal: String,
    title: Option<String>,
    brief: Option<String>,
    seeds: Vec<PathBuf>,
    budget_tokens: Option<u64>,
) -> Result<()> {
    let embed_dim = crate::semantic::open(root, cfg).ok().map(|e| e.dim());
    let m = mission::create(
        root,
        cfg,
        &NewMission {
            template,
            goal,
            title: title.unwrap_or_default(),
            brief: brief.unwrap_or_default(),
            seeds,
            budget_tokens,
            embed_dim,
        },
    )?;
    println!("Created mission {} ({}).", m.id, m.paths.dir.display());
    if !m.template.seeds.is_empty() {
        println!(
            "Packs that suit a {} mission: {} (examples/relate; build them with monk pack build, pass them with --seed).",
            m.template.name,
            m.template.seeds.join(", ")
        );
    }
    println!("Next: monk mission plan {}", m.id);
    Ok(())
}

/// The newest mission, for `status` with no id.
fn latest(root: &Path, cfg: &Config) -> Result<String> {
    mission::list(root, cfg)
        .into_iter()
        .find_map(Result::ok)
        .map(|i| i.id)
        .context("no missions yet: monk mission new <template> \"…\"")
}

fn status(m: &Mission) -> Result<()> {
    let i = m.info()?;
    println!("{} ({}): {}", i.title, i.template, i.goal);
    println!(
        "status: {}{}",
        i.status,
        if i.reason.is_empty() {
            String::new()
        } else {
            format!(" ({})", i.reason)
        }
    );
    println!(
        "plan: {}",
        i.plan_approved_at
            .as_deref()
            .map_or_else(|| "not approved".to_owned(), |a| format!("approved {a}"))
    );
    println!("tokens: {} of {}", i.used_tokens, i.budget_tokens);
    let counts: Vec<String> = i.tasks.iter().map(|(s, n)| format!("{n} {s}")).collect();
    println!("tasks: {}\n", counts.join(", "));
    print!("{}", plan::tree(&plan::tasks(&m.reader())?));
    let events = m.events(5)?;
    if !events.is_empty() {
        println!("\nlast events:");
        for e in events {
            println!(
                "  {} {} {}",
                e["at"].as_str().unwrap_or(""),
                e["event"].as_str().unwrap_or(""),
                e["task"].as_str().unwrap_or("")
            );
        }
    }
    Ok(())
}

fn print_progress(p: &Progress) {
    match p {
        Progress::Started { task, role, title } => eprintln!("→ {task} ({role}): {title}"),
        Progress::Finished { task, tokens, .. } => eprintln!("✓ {task} ({tokens} tokens)"),
        Progress::Failed { task, error, retry } => {
            eprintln!(
                "✗ {task}: {error}{}",
                if *retry { " (will retry)" } else { "" }
            );
        }
        Progress::Added { task, stage } => eprintln!("+ {task} ({stage})"),
    }
}

/// What a run needs. Sub-agents use the Messages API through Monk's own
/// loop: `auto` and `claude-code` become `anthropic` here (docs/adr/0033).
fn env(root: &Path, relate: &Relate, cfg: &Config) -> Env {
    let mut config = cfg.clone();
    if config.agent.is_auto() || config.agent.is_claude_code() {
        config.agent.provider = PROVIDER_ANTHROPIC.into();
    }
    let agent = config.agent.clone();
    let embedder = crate::semantic::open(root, cfg).ok().map(Arc::from);
    Env {
        root: root.to_path_buf(),
        clients: Arc::new(move || monk_agent::connect(&agent).map(|(c, _)| c)),
        harness: relate.clone(),
        embedder,
        config,
    }
}
