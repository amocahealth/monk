//! Commands that change vault files through reviewed patches and file
//! moves: `fix-links`, `mv`, `rm`, `trash`, `history` and `restore`.

use std::fs;
use std::path::Path;

use crate::LOCK_RETRIES;
use crate::print::{print_patches, print_renames, when};
use anyhow::{Context, Result, bail};
use monk_core::Config;
use monk_graph::{Relate, index_vault, queries};
use monk_vault::{Applied, FileOp, FixPlan, Patch, Resolver, TRASH_DIR, Target, Vault};

/// Links in the vault that still use a renamed note's old name.
pub(crate) fn plan_fixes(
    vault: &Vault,
    relate: &Relate,
    notes: &[monk_core::Note],
) -> Result<FixPlan> {
    let renames = queries::former_names(&relate.clone().read_only())?;
    if renames.is_empty() {
        return Ok(FixPlan::default());
    }
    Ok(vault.plan_link_fixes(notes, &renames)?)
}

/// Point at `monk fix-links` when links use old names. Returns how many
/// notes have them.
pub(crate) fn old_name_hint(
    vault: &Vault,
    relate: &Relate,
    notes: &[monk_core::Note],
) -> Result<usize> {
    let n = plan_fixes(vault, relate, notes)?.patches.len();
    if n > 0 {
        println!(
            "{n} note(s) link to a renamed note by its old name; `monk fix-links` shows the fix"
        );
    }
    Ok(n)
}

pub(crate) fn fix_links(root: &Path, relate: &Relate, apply: bool) -> Result<()> {
    let vault = Vault::open(root)?;
    // Index first: renames since the last index must be known, and the plan
    // must be made from the files as they are now.
    let outcome = index_vault(&vault, relate, LOCK_RETRIES)?;
    print_renames(&outcome.report.renamed, &outcome.report.edited_renames);
    let plan = plan_fixes(&vault, relate, &outcome.notes)?;
    for s in &plan.skipped {
        eprintln!("warning: skipped {}: {}", s.path, s.reason);
    }
    if plan.patches.is_empty() {
        println!("no links use an old note name");
        return Ok(());
    }

    let lines = print_patches(&plan.patches);
    if !apply {
        println!(
            "{lines} in {} note(s) would change; run `monk fix-links --apply` to write them",
            plan.patches.len()
        );
        return Ok(());
    }

    let mut written = 0;
    for patch in &plan.patches {
        match vault.apply_patch(patch)? {
            Applied::Written => written += 1,
            Applied::Skipped(why) => eprintln!("warning: skipped {}: {why}", patch.path),
        }
    }
    println!("fixed {written} of {} note(s)", plan.patches.len());
    let after = index_vault(&vault, relate, LOCK_RETRIES)?;
    println!(
        "re-indexed: {} links to missing notes remain",
        after.report.missing_links
    );
    Ok(())
}

/// Re-index after a write. The files are already changed, so a failure here
/// is a warning: `monk index` catches up later.
pub(crate) fn reindex(vault: &Vault, relate: &Relate) {
    match index_vault(vault, relate, LOCK_RETRIES) {
        Ok(o) => {
            print_renames(&o.report.renamed, &o.report.edited_renames);
            println!("re-indexed {} notes", o.notes.len());
        }
        Err(e) => eprintln!("warning: re-index failed ({e}); run `monk index`"),
    }
}

/// The note a user named, from a fresh scan: id, file name or alias, or its
/// path with `.md`.
pub(crate) fn named_note<'a>(
    notes: &'a [monk_core::Note],
    name: &str,
) -> Result<&'a monk_core::Note> {
    let Target::Note(id) = Resolver::new(notes).resolve(name) else {
        bail!("no note named {name:?}");
    };
    Ok(notes
        .iter()
        .find(|n| n.id == id)
        .expect("resolved to a scanned note"))
}

pub(crate) fn move_note(
    root: &Path,
    relate: &Relate,
    name: &str,
    to: &str,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let scan = vault.scan()?;
    let rel = name.trim_start_matches("./").trim_end_matches('/');
    let (from, folder) = if !rel.is_empty() && root.join(rel).is_dir() {
        (rel.to_owned(), true)
    } else if !rel.is_empty() && root.join(rel).is_file() {
        (rel.to_owned(), false)
    } else {
        (named_note(&scan.notes, name)?.path.clone(), false)
    };
    let file_name = from.rsplit('/').next().unwrap_or(&from);
    let to = to.trim_start_matches("./");
    let is_note = from.to_ascii_lowercase().ends_with(".md");
    let dest = if to.ends_with('/') || (!to.is_empty() && root.join(to).is_dir()) {
        format!("{}/{file_name}", to.trim_end_matches('/'))
    } else if is_note && !to.to_ascii_lowercase().ends_with(".md") {
        format!("{to}.md")
    } else {
        to.to_owned()
    };
    let plan = vault.plan_path_move(&scan.notes, &from, &dest)?;
    if folder {
        println!("move {from}/ -> {dest}/ ({} file(s))", plan.ops.len());
        for op in &plan.ops {
            if let FileOp::Move { from, to, .. } = op {
                println!("  {from} -> {to}");
            }
        }
    } else {
        println!("move {from} -> {dest}");
    }
    for s in &plan.skipped {
        eprintln!("warning: skipped {}: {}", s.path, s.reason);
    }
    let lines = print_patches(&plan.patches);
    if !apply {
        println!(
            "{lines} in {} note(s) would change; run again with --apply to move and write them",
            plan.patches.len()
        );
        return Ok(());
    }

    let mut not_moved = Vec::new();
    for op in &plan.ops {
        if let Applied::Skipped(why) = vault.apply_op(op)? {
            let FileOp::Move { from, .. } = op else {
                unreachable!("a move plan holds moves")
            };
            not_moved.push(format!("{from}: {why}"));
        }
    }
    let moved = plan.ops.len() - not_moved.len();
    if moved == 0 {
        bail!("not moved: {}", not_moved.join("; "));
    }
    println!("moved {from} -> {dest}");
    // Index before the link fixes: the moved files still have their old
    // content, so the graph sees renames and keeps the notes' identity.
    reindex(&vault, relate);
    if !not_moved.is_empty() {
        for why in &not_moved {
            eprintln!("warning: not moved {why}");
        }
        bail!(
            "{moved} of {} file(s) moved; link fixes were not written. \
             Move the rest with `monk mv`, then run `monk fix-links`",
            plan.ops.len()
        );
    }
    let mut written = 0;
    for patch in &plan.patches {
        match vault.apply_patch(patch)? {
            Applied::Written => written += 1,
            Applied::Skipped(why) => eprintln!("warning: skipped {}: {why}", patch.path),
        }
    }
    if !plan.patches.is_empty() {
        println!("fixed links in {written} of {} note(s)", plan.patches.len());
        reindex(&vault, relate);
    }
    if folder {
        let removed = vault.remove_empty_folders(&from)?;
        if root.join(&from).exists() {
            println!("kept {from}/: it still holds files Monk does not move");
        } else if !removed.is_empty() {
            println!("removed the empty folder {from}/");
        }
    }
    Ok(())
}

pub(crate) fn trash_file(root: &Path, relate: &Relate, name: &str, apply: bool) -> Result<()> {
    let vault = Vault::open(root)?;
    let scan = vault.scan()?;
    let rel = name.trim_start_matches("./");
    let (path, id) = if root.join(rel).is_file() {
        let id = scan
            .notes
            .iter()
            .find(|n| n.path == rel)
            .map(|n| n.id.clone());
        (rel.to_owned(), id)
    } else {
        let note = named_note(&scan.notes, name)?;
        (note.path.clone(), Some(note.id.clone()))
    };
    let op = vault.plan_trash(&path)?;
    let FileOp::Trash { trashed, .. } = &op else {
        unreachable!("plan_trash plans a trash")
    };
    println!("trash {path} -> {TRASH_DIR}/{trashed}");
    if let Some(id) = &id {
        let target = Target::Note(id.clone());
        let mut from: Vec<&str> = Resolver::new(&scan.notes)
            .resolve_all(&scan.notes)
            .into_iter()
            .filter(|l| l.from != id && l.target == target)
            .map(|l| l.from.as_str())
            .collect();
        from.dedup();
        if !from.is_empty() {
            println!(
                "{} note(s) link to it, and will link to a missing note: {}",
                from.len(),
                from.join(", ")
            );
        }
    }
    if !apply {
        println!("run again with --apply to move it to the trash");
        return Ok(());
    }
    match vault.apply_op(&op)? {
        Applied::Written => println!("moved {path} to {TRASH_DIR}/{trashed}"),
        Applied::Skipped(why) => bail!("not moved: {why}"),
    }
    reindex(&vault, relate);
    Ok(())
}

pub(crate) fn trash_list(root: &Path) -> Result<()> {
    let entries = Vault::open(root)?.trash()?;
    if entries.is_empty() {
        println!("the trash is empty");
    }
    for e in entries {
        let when =
            e.at.and_then(|s| chrono::DateTime::from_timestamp(i64::try_from(s).ok()?, 0))
                .map_or_else(
                    || "????-??-?? ??:??".to_owned(),
                    |t| {
                        t.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    },
                );
        if e.original == e.trashed {
            println!("{when}  {}", e.trashed);
        } else {
            println!("{when}  {}  (was {})", e.trashed, e.original);
        }
    }
    Ok(())
}

pub(crate) fn restore_file(
    root: &Path,
    relate: &Relate,
    trashed: &str,
    to: Option<&str>,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let op = vault.plan_restore(trashed, to)?;
    let FileOp::Restore { trashed, to, .. } = &op else {
        unreachable!("plan_restore plans a restore")
    };
    println!("restore {TRASH_DIR}/{trashed} -> {to}");
    if !apply {
        println!("run again with --apply to restore it");
        return Ok(());
    }
    match vault.apply_op(&op)? {
        Applied::Written => println!("restored {to}"),
        Applied::Skipped(why) => bail!("not restored: {why}"),
    }
    reindex(&vault, relate);
    Ok(())
}

/// Apply the history retention policy; a failure only warns.
pub(crate) fn prune_history(vault: &Vault, root: &Path) {
    let cfg = Config::load(root).unwrap_or_default().history;
    match vault.history().prune(cfg.keep_days, cfg.max_mb) {
        Ok(p) if p.snapshots > 0 => println!("history: pruned {} old version(s)", p.snapshots),
        Ok(_) => {}
        Err(e) => eprintln!("warning: could not prune the history: {e}"),
    }
}

/// Save new note versions to the history (`watch`); a failure only warns.
pub(crate) fn snapshot(vault: &Vault, notes: &[monk_core::Note]) {
    if let Err(e) = vault.snapshot_notes(notes, "watch") {
        eprintln!("warning: could not save note history: {e}");
    }
}

/// The vault-relative path a user means by `name`: a note in the vault, or
/// the path of one that only the history still has.
pub(crate) fn history_path(vault: &Vault, name: &str) -> Result<String> {
    let scan = vault.scan()?;
    if let Ok(note) = named_note(&scan.notes, name) {
        return Ok(note.path.clone());
    }
    let rel = name.trim_start_matches("./").trim_start_matches('/');
    let rel = if rel.to_ascii_lowercase().ends_with(".md") {
        rel.to_owned()
    } else {
        format!("{rel}.md")
    };
    if vault.history().latest(&rel)?.is_none() {
        bail!("no note named {name:?}, and no history for {rel}");
    }
    Ok(rel)
}

pub(crate) fn history_list(root: &Path, name: &str) -> Result<()> {
    let vault = Vault::open(root)?;
    let path = history_path(&vault, name)?;
    let snaps = vault.history().of(&path)?;
    if snaps.is_empty() {
        println!("no saved versions of {path} yet (`monk watch` and every Monk write save them)");
        return Ok(());
    }
    let current = fs::read(root.join(&path))
        .ok()
        .map(|b| monk_vault::history::hash_of(&b));
    println!("{path}");
    for (i, s) in snaps.iter().enumerate() {
        let mark = if current.as_deref() == Some(s.hash.as_str()) {
            "  (current)"
        } else {
            ""
        };
        println!(
            "  {:>3}  {}  {:<7} {:>8}  {}{mark}",
            i + 1,
            when(s.at),
            s.reason,
            format!("{} B", s.size),
            &s.hash[..12],
        );
    }
    println!("`monk restore {name:?} <number>` puts one back");
    Ok(())
}

pub(crate) fn restore_version(
    root: &Path,
    relate: &Relate,
    name: &str,
    version: &str,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let path = history_path(&vault, name)?;
    let snaps = vault.history().of(&path)?;
    let snap = match version.parse::<usize>() {
        Ok(n) if version.len() < 4 => snaps
            .get(n.wrapping_sub(1))
            .with_context(|| format!("{path} has {} saved version(s)", snaps.len()))?,
        _ => {
            let found: Vec<_> = snaps
                .iter()
                .filter(|s| s.hash.starts_with(&version.to_ascii_lowercase()))
                .collect();
            match found[..] {
                [s] => s,
                [] => bail!("no saved version of {path} matches {version:?}"),
                _ => bail!("{version:?} matches several versions; give more of the hash"),
            }
        }
    };
    let old = String::from_utf8(vault.history().read(&snap.hash)?)
        .context("that version is not UTF-8 text")?;
    println!("restore {path} to the version of {}", when(snap.at));
    let current = match vault.read_text(&path) {
        Ok((text, _)) => Some(text),
        Err(monk_vault::EditError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            None
        }
        Err(e) => return Err(e.into()),
    };
    let patch = match &current {
        Some(text) if *text == old => {
            println!("{path} already has this content");
            return Ok(());
        }
        Some(text) => {
            let patch = Patch::new(&path, text, old.clone());
            let lines = print_patches(std::slice::from_ref(&patch));
            println!("{lines} would change");
            Some(patch)
        }
        None => {
            println!("{path} does not exist; it would be created");
            None
        }
    };
    if !apply {
        println!("run again with --apply to write it (the current version is saved first)");
        return Ok(());
    }
    match &patch {
        Some(patch) => match vault.apply_patch(patch)? {
            Applied::Written => println!("restored {path}"),
            Applied::Skipped(why) => bail!("not restored: {why}"),
        },
        None => match vault.write_text(&path, None, &old)? {
            monk_vault::Saved::Written { .. } => println!("restored {path}"),
            monk_vault::Saved::Conflict { .. } => bail!("not restored: {path} exists now"),
        },
    }
    reindex(&vault, relate);
    Ok(())
}

/// `--param NAME=VALUE` values: JSON when they parse, else text.
pub(crate) fn query_params(raw: &[String]) -> Result<monk_graph::Params> {
    let mut params = monk_graph::Params::new();
    for p in raw {
        let Some((name, value)) = p.split_once('=') else {
            bail!("--param {p:?}: give NAME=VALUE");
        };
        let value = serde_json::from_str(value)
            .unwrap_or_else(|_| serde_json::Value::String(value.to_owned()));
        params.insert(name.trim().trim_start_matches('$').to_owned(), value);
    }
    Ok(params)
}

/// `monk query --write`: try the write, show it as file edits (or why it
/// does not round-trip), and apply it with `--apply` (docs/vfs.md).
pub(crate) fn query_write(
    root: &Path,
    relate: &Relate,
    cypher: &str,
    params: &monk_graph::Params,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    // The plan reads lines and links from the graph: bring it up to date.
    index_vault(&vault, relate, LOCK_RETRIES)?;
    let scan = vault.scan()?;
    let plan =
        monk_graph::vfs::plan_write(&vault, &scan.notes, &scan.files, relate, cypher, params)?;
    if plan.graph_only {
        // Working memory: the graph is where it lives (ADR 0013).
        for row in relate.query(cypher, params)? {
            println!("{}", serde_json::to_string(&row)?);
        }
        println!("{}", plan.summary());
        return Ok(());
    }
    for line in monk_agent::approval::describe_plan(&plan.ops, &plan.patches).lines() {
        println!("{line}");
    }
    for n in &plan.notices {
        println!("note: {n}");
    }
    for r in &plan.refused {
        println!("refused: {}: {}", r.element, r.reason);
    }
    println!("{}", plan.summary());
    if !plan.is_applicable() {
        if !plan.refused.is_empty() {
            bail!("nothing written: see docs/vfs.md for the writes that round-trip");
        }
        return Ok(());
    }
    if !apply {
        println!("run again with --apply to write it");
        return Ok(());
    }
    let mut skipped = Vec::new();
    for op in &plan.ops {
        if let Applied::Skipped(why) = vault.apply_op(op)? {
            skipped.push(format!("{}: {why}", monk_agent::approval::op_path(op)));
        }
    }
    for p in &plan.patches {
        if let Applied::Skipped(why) = vault.apply_patch(p)? {
            skipped.push(format!("{}: {why}", p.path));
        }
    }
    for s in &skipped {
        eprintln!("not written: {s}");
    }
    reindex(&vault, relate);
    if !skipped.is_empty() {
        bail!("{} change(s) were not written", skipped.len());
    }
    Ok(())
}
