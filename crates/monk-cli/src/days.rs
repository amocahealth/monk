//! `monk today`, `daily`, `week`, `month`, `day`, `tasks` and `done`:
//! periodic notes, what is on a day, and tasks.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use anyhow::{Result, bail};
use chrono::Local;
use monk_app::{App, Period};
use monk_core::{Config, Note, Task};
use monk_graph::Relate;
use monk_vault::tasks::{TaskQuery, done_patch, find};
use monk_vault::{Applied, Vault};
use serde_json::json;

use super::{print_patches, reindex};
use crate::types::ReportFormat;

/// Print the path of the period's note, creating it if needed.
pub(crate) fn periodic(root: &Path, period: Period, date: Option<&str>) -> Result<()> {
    println!("{}", App::open(root)?.periodic(period, date)?.path);
    Ok(())
}

fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// `today`, `tomorrow`, `yesterday` or a date, as `YYYY-MM-DD`.
fn day_arg(date: &str) -> Result<String> {
    TaskQuery::parse(&format!("due:{date}"), &today())
        .ok()
        .and_then(|q| match q.due {
            Some(monk_vault::tasks::DueFilter::On(d)) => Some(d),
            _ => None,
        })
        .ok_or_else(|| anyhow::anyhow!("not a date: {date}"))
}

/// What is on a day: its daily note, notes whose date properties or links
/// name it, and tasks due, scheduled, started or done on it.
pub(crate) fn day(root: &Path, date: Option<&str>, format: ReportFormat) -> Result<()> {
    let day = day_arg(date.unwrap_or("today"))?;
    let notes = Vault::open(root)?.scan()?.notes;
    let mut on: Vec<(&str, &str)> = Vec::new();
    for n in &notes {
        for d in n.days.iter().filter(|d| d.day == day) {
            on.push((d.via.as_str(), n.path.as_str()));
        }
    }
    let mut tasks: Vec<(&str, &Note, &Task)> = Vec::new();
    for n in &notes {
        for t in &n.tasks {
            for (what, d) in [
                ("due", &t.due),
                ("scheduled", &t.scheduled),
                ("start", &t.start),
                ("done", &t.done),
            ] {
                if d.as_deref() == Some(day.as_str()) {
                    tasks.push((what, n, t));
                }
            }
        }
    }
    if format == ReportFormat::Json {
        let notes: Vec<_> = on
            .iter()
            .map(|(via, path)| json!({"via": via, "path": path}))
            .collect();
        let tasks: Vec<_> = tasks
            .iter()
            .map(|(what, n, t)| json!({"on": what, "path": n.path, "task": t}))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"day": day, "notes": notes, "tasks": tasks}))?
        );
        return Ok(());
    }
    println!("{day}");
    if on.is_empty() && tasks.is_empty() {
        println!("  nothing");
    }
    // The daily note first, then by how, then by path.
    on.sort_by_key(|(via, path)| (*via != "daily", *via, *path));
    for (via, path) in on {
        let via = if via == "daily" { "daily note" } else { via };
        println!("  {via:<12} {path}");
    }
    for (what, n, t) in tasks {
        println!(
            "  {what:<12} {}:{}  [{}] {}",
            n.path, t.line, t.mark, t.text
        );
    }
    Ok(())
}

pub(crate) fn tasks(root: &Path, query: &str, format: ReportFormat) -> Result<()> {
    let q = TaskQuery::parse(query, &today()).map_err(anyhow::Error::msg)?;
    let notes = Vault::open(root)?.scan()?.notes;
    let found = find(&notes, &q);
    if format == ReportFormat::Json {
        let rows: Vec<_> = found
            .iter()
            .map(|(n, t)| json!({"path": n.path, "task": t}))
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    for (n, t) in &found {
        println!("{}:{}  [{}] {}", n.path, t.line, t.mark, t.text);
    }
    if found.is_empty() {
        println!("no tasks");
    }
    Ok(())
}

/// Mark a task done: `PATH:LINE`, or words that match one open task.
pub(crate) fn done(root: &Path, relate: &Relate, task: &str, apply: bool) -> Result<()> {
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let by_line = task.rsplit_once(':').and_then(|(path, line)| {
        let line: usize = line.parse().ok()?;
        let note = notes
            .iter()
            .find(|n| n.path == path || n.id.as_str() == path)?;
        Some((note, note.tasks.iter().find(|t| t.line == line)))
    });
    let (note, t) = match by_line {
        Some((note, Some(t))) => (note, t),
        Some((note, None)) => bail!("{} has no task on that line", note.path),
        None => {
            let q = TaskQuery::parse(task, &today()).map_err(anyhow::Error::msg)?;
            let found = find(&notes, &q);
            match found.as_slice() {
                [one] => *one,
                [] => bail!("no open task matches {task:?}"),
                many => {
                    eprintln!("{} open tasks match; name one by PATH:LINE:", many.len());
                    for (n, t) in many {
                        eprintln!("  {}:{}  [{}] {}", n.path, t.line, t.mark, t.text);
                    }
                    bail!("more than one task matches {task:?}");
                }
            }
        }
    };
    if t.status == monk_core::TaskStatus::Done {
        bail!("{}:{} is already done", note.path, t.line);
    }
    let (text, _) = vault.read_text(&note.path)?;
    let done_date = Config::load(root)?.tasks.done_date;
    let Some(patch) = done_patch(&note.path, &text, t, &today(), done_date) else {
        bail!("{}:{} changed since the scan; try again", note.path, t.line);
    };
    let lines = print_patches(std::slice::from_ref(&patch));
    if !apply {
        println!("{lines} would change; run again with --apply to write it");
        return Ok(());
    }
    match vault.apply_patch(&patch)? {
        Applied::Written => println!("done: {}:{}", note.path, t.line),
        Applied::Skipped(why) => bail!("not written: {why}"),
    }
    reindex(&vault, relate);
    Ok(())
}

/// Answers to a template's `{{prompt:…}}` questions: from `--var
/// QUESTION=ANSWER`, then asked on the terminal for the rest.
pub(crate) fn answers(
    vars: &[String],
    questions: &[String],
) -> Result<std::collections::BTreeMap<String, String>> {
    let mut out = std::collections::BTreeMap::new();
    for v in vars {
        let Some((k, val)) = v.split_once('=') else {
            bail!("--var takes NAME=VALUE, not {v:?}");
        };
        out.insert(k.trim().to_owned(), val.to_owned());
    }
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return Ok(out);
    }
    for q in questions {
        if out.contains_key(q) {
            continue;
        }
        print!("{q} ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        stdin.lock().read_line(&mut line)?;
        out.insert(q.clone(), line.trim_end_matches(['\n', '\r']).to_owned());
    }
    Ok(out)
}
