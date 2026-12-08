//! `monk search`, `attachments`, `mentions`, `merge`, `extract`,
//! `outline` and `random`: what notes hold and how they connect.

use std::path::Path;

use anyhow::{Result, bail};
use monk_graph::Relate;
use monk_vault::compose::ComposePlan;
use monk_vault::mentions::{find_mentions, link_mentions};
use monk_vault::{Applied, FileOp, Vault, attachments, content};
use serde_json::json;

use super::{named_note, open_in_browser, print_patches, reindex};
use crate::types::ReportFormat;

pub(crate) fn attachments(root: &Path, orphans: bool, format: ReportFormat) -> Result<()> {
    let vault = Vault::open(root)?;
    let scan = vault.scan()?;
    let all = attachments::attachments(&scan.files, &scan.notes);
    let shown: Vec<_> = all
        .iter()
        .filter(|a| !orphans || a.used_by.is_empty())
        .collect();
    if format == ReportFormat::Json {
        let rows: Vec<_> = shown
            .iter()
            .map(|a| json!({"path": a.path, "used_by": a.used_by}))
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    for a in &shown {
        match a.used_by.as_slice() {
            [] => println!("{}  (unused)", a.path),
            [one] => println!("{}  <- {one}", a.path),
            many => println!("{}  <- {} notes", a.path, many.len()),
        }
    }
    let folder = attachments::AttachmentFolder::load(root, &monk_core::Config::load(root)?);
    let unused = all.iter().filter(|a| a.used_by.is_empty()).count();
    println!(
        "{} attachment(s), {unused} unused; new ones go to {}",
        all.len(),
        folder.describe()
    );
    Ok(())
}

pub(crate) fn mentions(
    root: &Path,
    relate: &Relate,
    name: &str,
    link: Option<&[usize]>,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let note = named_note(&notes, name)?;
    let read = |p: &str| vault.read_text(p).ok().map(|(t, _)| t);
    let found = find_mentions(note, &notes, read);
    if found.is_empty() {
        println!("no unlinked mentions of {}", note.id);
        return Ok(());
    }
    for (i, m) in found.iter().enumerate() {
        println!("{:>3}. {}:{}  {}", i + 1, m.path, m.line, m.context);
    }
    let Some(picked) = link else {
        println!(
            "{} unlinked mention(s); link them with --link (or --link 1,3 for some)",
            found.len()
        );
        return Ok(());
    };
    let chosen: Vec<_> = if picked.is_empty() {
        found.clone()
    } else {
        let mut out = Vec::new();
        for &n in picked {
            let Some(m) = n.checked_sub(1).and_then(|i| found.get(i)) else {
                bail!(
                    "there is no mention {n}; they are numbered 1 to {}",
                    found.len()
                );
            };
            out.push(m.clone());
        }
        out
    };
    let patches = link_mentions(note, &notes, &chosen, read);
    let lines = print_patches(&patches);
    if !apply {
        println!(
            "{lines} in {} note(s) would change; run again with --apply to write them",
            patches.len()
        );
        return Ok(());
    }
    let mut written = 0;
    for p in &patches {
        match vault.apply_patch(p)? {
            Applied::Written => written += 1,
            Applied::Skipped(why) => eprintln!("warning: skipped {}: {why}", p.path),
        }
    }
    println!("linked mentions in {written} of {} note(s)", patches.len());
    reindex(&vault, relate);
    Ok(())
}

pub(crate) fn merge(
    root: &Path,
    relate: &Relate,
    into: &str,
    from: &str,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let (a, b) = (named_note(&notes, into)?, named_note(&notes, from)?);
    let plan = vault.plan_merge(&notes, &a.id, &b.id)?;
    println!("merge {} into {} (then trash {})", b.path, a.path, b.path);
    show_and_apply(&vault, relate, &plan, apply)
}

pub(crate) fn extract(
    root: &Path,
    relate: &Relate,
    name: &str,
    heading: &str,
    title: Option<&str>,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let note = named_note(&notes, name)?;
    let plan = vault.plan_extract(&notes, &note.id, heading, title)?;
    println!(
        "extract {:?} from {} into {}",
        heading, note.path, plan.target
    );
    show_and_apply(&vault, relate, &plan, apply)
}

fn show_and_apply(vault: &Vault, relate: &Relate, plan: &ComposePlan, apply: bool) -> Result<()> {
    for op in &plan.create {
        if let FileOp::Put { path, content, .. } = op {
            println!("{path} (new)");
            for (i, line) in String::from_utf8_lossy(content).lines().enumerate() {
                println!("  {:>5} + {line}", i + 1);
            }
        }
    }
    let lines = print_patches(&plan.patches);
    for op in &plan.trash {
        if let FileOp::Trash { path, .. } = op {
            println!("{path} -> .trash/");
        }
    }
    if !apply {
        println!(
            "{lines} in {} note(s) would change; run again with --apply to write them",
            plan.patches.len()
        );
        return Ok(());
    }
    for op in &plan.create {
        if let Applied::Skipped(why) = vault.apply_op(op)? {
            bail!("nothing written: {why}");
        }
    }
    let mut skipped = Vec::new();
    for p in &plan.patches {
        if let Applied::Skipped(why) = vault.apply_patch(p)? {
            skipped.push(format!("{}: {why}", p.path));
        }
    }
    if skipped.is_empty() {
        for op in &plan.trash {
            if let Applied::Skipped(why) = vault.apply_op(op)? {
                eprintln!("warning: not trashed: {why}");
            }
        }
    }
    println!("wrote {}", plan.target);
    reindex(vault, relate);
    if !skipped.is_empty() {
        for s in &skipped {
            eprintln!("warning: skipped {s}");
        }
        bail!(
            "some notes changed since they were read, so nothing was trashed; check them and run `monk fix-links`"
        );
    }
    Ok(())
}

pub(crate) fn outline(root: &Path, name: &str, format: ReportFormat) -> Result<()> {
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let note = named_note(&notes, name)?;
    let (text, _) = vault.read_text(&note.path)?;
    let headings = content::outline(&text);
    if format == ReportFormat::Json {
        println!("{}", serde_json::to_string_pretty(&headings)?);
        return Ok(());
    }
    let top = headings.iter().map(|h| h.level).min().unwrap_or(1);
    for h in &headings {
        println!("{}{}  :{}", "  ".repeat(h.level - top), h.text, h.line);
    }
    if headings.is_empty() {
        println!("{} has no headings", note.path);
    }
    Ok(())
}

pub(crate) fn random(root: &Path, open: bool) -> Result<()> {
    use std::hash::{BuildHasher, Hasher};
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    if notes.is_empty() {
        bail!("the vault has no notes");
    }
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    let note = &notes[(h.finish() % notes.len() as u64) as usize];
    println!("{}", note.path);
    if open {
        open_in_browser(&root.join(&note.path));
    }
    Ok(())
}

pub(crate) fn search(root: &Path, query: &str, limit: usize, format: ReportFormat) -> Result<()> {
    let expr = monk_vault::search::parse(query).map_err(anyhow::Error::msg)?;
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let hits = monk_vault::search::search(&expr, &notes, |n| {
        vault.read_text(&n.path).ok().map(|(t, _)| t)
    });
    let total = hits.len();
    let shown = &hits[..total.min(limit)];
    if format == ReportFormat::Json {
        println!("{}", serde_json::to_string_pretty(shown)?);
        return Ok(());
    }
    for h in shown {
        println!("{}  {}", h.path, h.title);
        for (n, line) in &h.lines {
            let line: String = line.chars().take(160).collect();
            println!("  {n:>5}  {line}");
        }
        if h.matches > h.lines.len() {
            println!("         ({} more lines)", h.matches - h.lines.len());
        }
    }
    match total {
        0 => println!("no notes match"),
        n if n > limit => println!("{limit} of {n} notes; -l {n} shows all"),
        n => println!("{n} note(s)"),
    }
    Ok(())
}
