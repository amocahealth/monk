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
use monk_graph::{Relate, index_vault};
use monk_vault::{Debounce, Vault, VaultWatcher};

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
    let first = index_vault(&vault, relate, LOCK_RETRIES)?;
    print_outcome(&first);
    prune_history(&vault, root);
    snapshot(&vault, &first.notes);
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
    embed(&first.notes);
    let mut hinted = old_name_hint(&vault, relate, &first)?;
    println!(
        "watching {} (debounce {debounce_ms} ms, Ctrl-C to stop)",
        root.display()
    );
    let auto = AutoCommit::new(root);
    let mut last_commit = Instant::now();

    loop {
        // With auto-commit on, wake up when the next commit is due even if
        // nothing changes.
        let wait = auto.as_ref().map(|a| {
            a.every
                .saturating_sub(last_commit.elapsed())
                .max(Duration::from_secs(1))
        });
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
        let outcome = match index_vault(&vault, relate, LOCK_RETRIES) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("error: re-index failed, will retry on the next change: {e}");
                continue;
            }
        };
        for issue in &outcome.issues {
            eprintln!("warning: skipped {}: {}", issue.path.display(), issue.error);
        }
        snapshot(&vault, &outcome.notes);
        let r = &outcome.report;
        if r.added + r.updated + r.removed + r.renamed.len() == 0 {
            continue; // saved without changing content, or a non-note path
        }
        embed(&outcome.notes);
        let what = match batch.paths.len() {
            _ if batch.rescan => "rescan".to_owned(),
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
            outcome.notes.len(),
            started.elapsed().as_millis()
        );
        print_renames(&outcome);
        // Say it once per change in the count, not after every save.
        match plan_fixes(&vault, relate, &outcome.notes) {
            Ok(plan) if plan.patches.len() != hinted => {
                hinted = plan.patches.len();
                if hinted > 0 {
                    println!(
                        "{hinted} note(s) link to a renamed note by its old name; `monk fix-links` shows the fix"
                    );
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("warning: could not check for old link names: {e}"),
        }
    }
    Ok(())
}
