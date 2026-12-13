//! `monk watch`: re-index the vault as files change.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::LOCK_RETRIES;
use crate::files::{old_name_hint, plan_fixes, prune_history, snapshot};
use crate::print::{print_outcome, print_renames};
use crate::semantic;
use crate::share::AutoCommit;
use anyhow::Result;
use monk_core::Config;
use monk_graph::vfs::LiveVault;
use monk_graph::{IndexOutcome, Relate};
use monk_vault::{Debounce, Vault, VaultWatcher};

/// How often `monk watch` asks whether a scheduled memory backup is due.
const MEMORY_CHECK: Duration = Duration::from_secs(600);

/// Run a due backup of long-term memory on its own thread, so the watcher
/// keeps up; a second process doing the same is skipped by its lock.
fn backup_memory(root: &Path, cfg: &Config) {
    let (root, cfg) = (root.to_path_buf(), cfg.clone());
    std::thread::spawn(move || {
        let store = cfg.memory_store_path();
        match monk_memory::schedule::run_due(&root, &cfg, &store) {
            Ok(Some(ran)) => println!("{ran}"),
            Ok(None) => {}
            Err(e) => eprintln!("warning: scheduled memory backup failed: {e}"),
        }
    });
}

pub(crate) fn watch(root: &Path, relate: &Relate, debounce_ms: u64) -> Result<()> {
    let vault = Vault::open(root)?;
    let cfg = Config::load(root)?;
    // Keep the store open while watching; other `monk` commands write
    // through the server instead of waiting for the lock.
    let _server = cfg
        .graph
        .serve
        .then(|| {
            monk_graph::serve::serve_unless_served(&cfg.graph.relate_bin, &cfg.graph_path(root))
        })
        .flatten();
    // Start watching before the first index, so a save made while it runs
    // is not lost.
    let watcher = VaultWatcher::new(root)?;
    let debounce = Debounce {
        quiet: Duration::from_millis(debounce_ms),
        ..Debounce::default()
    };
    // The vault stays parsed in memory; each batch re-reads only the files
    // it names and syncs them (docs/adr/0034).
    let (mut live, first) = LiveVault::load(&vault, relate, LOCK_RETRIES)?;
    print_outcome(&IndexOutcome {
        notes: live.notes().to_vec(),
        issues: first.issues,
        bad_canvases: live.bad_canvases().to_vec(),
        report: first.report,
        restored: first.restored,
    });
    prune_history(&vault, root);
    snapshot(&vault, live.notes());
    // Without a model the watcher just does not embed. A change of
    // `[embed]` is picked up before the next sync.
    let embedding = std::cell::RefCell::new((cfg.clone(), semantic::open(root, &cfg).ok()));
    let embed = |notes: &[monk_core::Note]| {
        let (cfg, embedder) = &mut *embedding.borrow_mut();
        semantic::reload(root, cfg, embedder);
        if let Some(e) = embedder {
            match semantic::sync(root, cfg, relate, notes, e.as_ref()) {
                Ok(r) => semantic::print_report(&r),
                Err(e) => eprintln!("warning: embedding notes failed: {e:#}"),
            }
        }
    };
    embed(live.notes());
    let mut hinted = old_name_hint(&vault, relate, live.notes())?;
    println!(
        "watching {} (debounce {debounce_ms} ms, Ctrl-C to stop)",
        root.display()
    );
    let auto = AutoCommit::new(root);
    let mut last_commit = Instant::now();
    // Scheduled backups of long-term memory: checked now and every few
    // minutes; `run_due` decides from the record whether one is due.
    let memory_every = (cfg.memory.backup_every_hours > 0).then_some(MEMORY_CHECK);
    let mut last_memory: Option<Instant> = None;

    loop {
        if memory_every.is_some() && last_memory.is_none_or(|t| t.elapsed() >= MEMORY_CHECK) {
            backup_memory(root, &cfg);
            last_memory = Some(Instant::now());
        }
        // With auto-commit or scheduled backups on, wake up when the next
        // is due even if nothing changes.
        let commit_wait = auto.as_ref().map(|a| {
            a.every
                .saturating_sub(last_commit.elapsed())
                .max(Duration::from_secs(1))
        });
        let memory_wait = memory_every.map(|every| {
            every
                .saturating_sub(last_memory.map_or(every, |t| t.elapsed()))
                .max(Duration::from_secs(1))
        });
        let wait = match (commit_wait, memory_wait) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let asked = Instant::now();
        let batch = watcher.next_batch(debounce, wait)?;
        if let Some(a) = &auto
            && last_commit.elapsed() >= a.every
        {
            a.run();
            last_commit = Instant::now();
        }
        let Some(batch) = batch else {
            match wait {
                // The timeout passed: keep watching.
                Some(w) if asked.elapsed() + Duration::from_millis(50) >= w => continue,
                _ => break, // the watcher shut down
            }
        };
        let started = Instant::now();
        // A failed sync is rolled back by Relate; report it and keep
        // watching, so one bad moment (or a long-held lock) is not fatal.
        let outcome = match live.apply(&vault, relate, &batch, LOCK_RETRIES) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("error: re-index failed, will retry on the next change: {e}");
                // Read everything again next time: the batch is not in the graph.
                let rescan = monk_vault::Batch {
                    rescan: true,
                    ..Default::default()
                };
                if let Err(e) = live.apply(&vault, relate, &rescan, LOCK_RETRIES) {
                    eprintln!("error: rescan failed too: {e}");
                }
                continue;
            }
        };
        for issue in &outcome.issues {
            eprintln!("warning: skipped {}: {}", issue.path.display(), issue.error);
        }
        snapshot(&vault, live.notes());
        let r = &outcome.report;
        if r.added + r.updated + r.removed + r.renamed.len() == 0 {
            continue; // saved without changing content, or a non-note path
        }
        embed(live.notes());
        let what = match batch.paths.len() {
            _ if batch.rescan || outcome.rescanned => "rescan".to_owned(),
            1..=3 => batch
                .paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
            n => format!("{n} paths"),
        };
        println!(
            "{what}: {} added, {} updated, {} removed, {} renamed ({} notes, {} ms)",
            r.added,
            r.updated,
            r.removed,
            r.renamed.len(),
            live.notes().len(),
            started.elapsed().as_millis()
        );
        print_renames(&r.renamed, &r.edited_renames);
        // Say it once per change in the count, not after every save.
        match plan_fixes(&vault, relate, live.notes()) {
            Ok(plan) if plan.patches.len() != hinted => {
                hinted = plan.patches.len();
                if hinted > 0 {
                    propose_link_fixes(root, cfg.vfs.on_rename, hinted);
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("warning: could not check for old link names: {e}"),
        }
    }
    Ok(())
}

/// Links still use a renamed note's old name: queue a "fix links" proposal
/// for review (`[vfs] on_rename = "propose"`, the default) unless one is
/// already waiting, or only say so.
fn propose_link_fixes(root: &std::path::Path, on_rename: monk_core::OnRename, count: usize) {
    if on_rename == monk_core::OnRename::Propose {
        let waiting = monk_agent::pending::list(root)
            .map(|p| p.iter().any(|p| p.tool == "fix_links"))
            .unwrap_or(false);
        if waiting {
            println!(
                "{count} note(s) link to a renamed note by its old name; a fix is waiting in `monk proposals review`"
            );
            return;
        }
        let input = serde_json::json!({
            "reason": "notes were renamed outside Monk; links still use the old names",
        });
        match monk_agent::pending::save(root, "fix_links", &input, "monk watch") {
            Ok(id) => {
                println!(
                    "{count} note(s) link to a renamed note by its old name; proposed a fix ({id}), review it with `monk proposals review`"
                );
                return;
            }
            Err(e) => eprintln!("warning: could not queue the link fix: {e}"),
        }
    }
    println!(
        "{count} note(s) link to a renamed note by its old name; `monk fix-links` shows the fix"
    );
}
