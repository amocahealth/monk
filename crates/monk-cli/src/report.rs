//! `monk report`: ask the agent for a report, check one, list them
//! (docs/reports.md).

use std::path::Path;

use anyhow::{Context, Result, bail};
use monk_agent::report::{self, Kind, Scope};
use monk_graph::Relate;
use monk_vault::Vault;

use crate::cli::ReportCmd;

pub(crate) fn run(root: &Path, relate: &Relate, action: ReportCmd) -> Result<()> {
    match action {
        ReportCmd::New {
            kind,
            folder,
            tag,
            base,
            search,
            notes,
            title,
            dry_run,
            thinking,
        } => {
            let kind = Kind::parse(&kind).with_context(|| {
                let names: Vec<&str> = Kind::ALL.iter().map(|k| k.as_str()).collect();
                format!("no report kind {kind:?}; use one of {}", names.join(", "))
            })?;
            let scope = match (folder, tag, base, search) {
                (Some(f), ..) => Scope::Folder(f),
                (_, Some(t), ..) => Scope::Tag(t),
                (_, _, Some(b), _) => {
                    Scope::from_form("base", &b).context("--base needs a path")?
                }
                (_, _, _, Some(q)) => Scope::Search(q),
                _ if !notes.is_empty() => Scope::Notes(notes),
                _ => bail!("say which notes: --folder, --tag, --base, --search or --note"),
            };
            new(
                root,
                relate,
                kind,
                title.as_deref(),
                &scope,
                dry_run,
                thinking,
            )
        }
        ReportCmd::Check { note } => check(root, &note),
        ReportCmd::List => list(root),
    }
}

fn clock() -> monk_vault::base::Clock {
    let now = chrono::Local::now();
    monk_vault::base::Clock {
        today: now.format("%Y-%m-%d").to_string(),
        now_ms: now.naive_local().and_utc().timestamp_millis(),
    }
}

fn new(
    root: &Path,
    relate: &Relate,
    kind: Kind,
    title: Option<&str>,
    scope: &Scope,
    dry_run: bool,
    thinking: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let (sources, total) = scope.resolve(&vault, &notes, &clock())?;
    let title = match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_owned(),
        None => format!("{}: {}", kind.label(), scope.describe()),
    };
    let outline = report::outline(&vault, kind);
    let question = report::compose(kind, &title, scope, &sources, total, &outline);
    if dry_run {
        println!("{question}");
        return Ok(());
    }
    eprintln!(
        "Asking for a {} over {} note(s); it goes to {} once you approve it.",
        kind.label().to_lowercase(),
        sources.len(),
        report::path_for(&title)
    );
    crate::agent::ask(root, relate, &question, thinking)
}

fn find<'a>(notes: &'a [monk_core::Note], name: &str) -> Option<&'a monk_core::Note> {
    let key = name.trim().trim_end_matches(".md");
    notes
        .iter()
        .find(|n| n.path.trim_end_matches(".md") == key)
        .or_else(|| match monk_vault::Resolver::new(notes).resolve(key) {
            monk_vault::Target::Note(id) => notes.iter().find(|n| n.id == id),
            monk_vault::Target::Missing(_) => None,
        })
}

fn check(root: &Path, name: &str) -> Result<()> {
    let notes = Vault::open(root)?.scan()?.notes;
    let note = find(&notes, name).with_context(|| format!("no note named {name:?}"))?;
    if !report::is_report(note) {
        bail!("{} is not a report (type: Report)", note.path);
    }
    let c = report::check(note, &notes);
    println!(
        "{}: {} source(s) cited, generated {}",
        note.path,
        c.citations.sources.len(),
        c.generated_at.as_deref().unwrap_or("at an unknown time")
    );
    for b in &c.citations.broken {
        println!("  broken  {}: {}", b.text, b.why);
    }
    for m in &c.missing {
        println!("  missing source {m}");
    }
    for s in &c.stale {
        println!("  changed {s}");
    }
    let problems = c.citations.broken.len() + c.missing.len() + c.stale.len();
    if problems > 0 {
        bail!(
            "{problems} problem(s); regenerate the report from the app, or `monk ask` to update it"
        );
    }
    println!("ok: every citation resolves and no source changed since");
    Ok(())
}

fn list(root: &Path) -> Result<()> {
    let notes = Vault::open(root)?.scan()?.notes;
    let mut reports: Vec<_> = notes.iter().filter(|n| report::is_report(n)).collect();
    let at = |n: &monk_core::Note| {
        n.frontmatter
            .get("generated_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned()
    };
    reports.sort_by_key(|n| std::cmp::Reverse(at(n)));
    if reports.is_empty() {
        println!("no reports yet: monk report new briefing --folder <FOLDER>");
    }
    for n in reports {
        let c = report::check(n, &notes);
        let kind = n
            .frontmatter
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("report");
        let mut flags = Vec::new();
        if !c.stale.is_empty() {
            flags.push(format!("{} changed", c.stale.len()));
        }
        if !c.citations.broken.is_empty() {
            flags.push(format!("{} broken", c.citations.broken.len()));
        }
        println!(
            "{}\t{kind}\t{}\t{} source(s){}",
            n.path,
            at(n),
            report::sources_of(n).len(),
            if flags.is_empty() {
                String::new()
            } else {
                format!("\t{}", flags.join(", "))
            }
        );
    }
    Ok(())
}
