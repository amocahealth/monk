//! Search across files in a project (`monk_app::grep`): the search runs on
//! a thread of its own and its results come in as they are found; replace
//! across files is planned, shown for review, then written.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dioxus::prelude::*;
use monk_app::grep::{self, FileHits};

use crate::actions;
use crate::session::Session;
use crate::state::{Grep, Ui};

/// Quiet time after the last keystroke before the search runs.
const TYPE_DELAY: Duration = Duration::from_millis(250);

/// How often found files are moved onto the page while a search runs.
const BATCH: Duration = Duration::from_millis(80);

/// Change the query (or one of its options), then search again once
/// typing pauses.
pub(crate) fn set_query(s: &Session, mut ui: Ui, change: impl FnOnce(&mut Grep)) {
    let generation = {
        let mut g = ui.grep.write();
        change(&mut g);
        g.review = None;
        g.generation += 1;
        g.generation
    };
    let s = s.clone();
    ui.spawn(async move {
        tokio::time::sleep(TYPE_DELAY).await;
        if ui.grep.peek().generation == generation {
            run(&s, ui);
        }
    });
}

/// Search now, dropping a search still running.
pub(crate) fn run(s: &Session, mut ui: Ui) {
    let (query, generation, stop) = {
        let mut g = ui.grep.write();
        if let Some(old) = g.stop.take() {
            old.store(true, Ordering::Relaxed);
        }
        g.generation += 1;
        g.files.clear();
        g.review = None;
        g.running = false;
        g.status = None;
        g.title = None;
        if g.query.text.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        g.stop = Some(stop.clone());
        (g.query.clone(), g.generation, stop)
    };
    let re = match query.compile() {
        Ok(re) => re,
        Err(e) => {
            ui.grep.write().status = Some(format!("Not a valid pattern: {e}"));
            return;
        }
    };
    ui.grep.write().running = true;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<FileHits>();
    let (done_tx, mut done_rx) = tokio::sync::oneshot::channel();
    let root = s.app.root().to_path_buf();
    let thread_stop = stop.clone();
    let started = std::thread::Builder::new()
        .name("monk-grep".into())
        .spawn(move || {
            let summary = grep::search(&root, &re, &thread_stop, &|f| {
                _ = tx.send(f);
            });
            _ = done_tx.send(summary);
        });
    if let Err(e) = started {
        ui.grep.write().running = false;
        return ui.error(format!("cannot search: {e}"));
    }
    ui.spawn(async move {
        loop {
            tokio::time::sleep(BATCH).await;
            let mut batch = Vec::new();
            while let Ok(f) = rx.try_recv() {
                batch.push(f);
            }
            let finished = done_rx.try_recv().ok();
            if ui.grep.peek().generation != generation {
                stop.store(true, Ordering::Relaxed);
                return;
            }
            if !batch.is_empty() {
                let mut g = ui.grep.write();
                g.files.extend(batch);
                g.files.sort_by(|a, b| a.path.cmp(&b.path));
            }
            if let Some(sum) = finished {
                // The last files may have come after the batch was taken.
                let mut g = ui.grep.write();
                while let Ok(f) = rx.try_recv() {
                    g.files.push(f);
                }
                g.files.sort_by(|a, b| a.path.cmp(&b.path));
                g.running = false;
                g.stop = None;
                g.status = Some(describe(&g.files, sum));
                return;
            }
        }
    });
}

/// "12 results in 3 files", and why it stopped early if it did.
fn describe(files: &[FileHits], sum: grep::Summary) -> String {
    let hits: usize = files.iter().map(|f| f.lines.len()).sum();
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut text = if hits == 0 {
        format!("No results in {}", plural(sum.files, "file", "files"))
    } else {
        format!(
            "{} in {}",
            plural(hits, "result", "results"),
            plural(files.len(), "file", "files")
        )
    };
    if sum.stopped && hits >= grep::MAX_HITS {
        text.push_str(&format!(
            "; stopped at {} (narrow the search)",
            grep::MAX_HITS
        ));
    }
    text
}

/// Open a result: the file, with the caret on the match.
pub(crate) fn open_hit(s: &Session, ui: Ui, path: &str, line: usize, column: usize) {
    actions::open(s, ui, path);
    if ui.view.peek().path() != Some(path) {
        return;
    }
    if ui.note().is_some_and(|n| n.is_code()) {
        actions::code::reveal(s, ui, line, column);
    } else {
        actions::goto_line(ui, line);
    }
}

/// Plan replacing every match in the files found, for review.
pub(crate) fn plan_replace(s: &Session, mut ui: Ui) {
    let (query, with, paths) = {
        let g = ui.grep.peek();
        let paths: Vec<String> = g.files.iter().map(|f| f.path.clone()).collect();
        (g.query.clone(), g.replacement.clone(), paths)
    };
    if paths.is_empty() {
        return ui.error("Nothing to replace: search first.");
    }
    let re = match query.compile() {
        Ok(re) => re,
        Err(e) => return ui.error(format!("Not a valid pattern: {e}")),
    };
    // Unsaved typing would be overwritten: save it first.
    if !actions::settle(s, ui) {
        return;
    }
    match s.app.plan_replace(&paths, &re, &with, query.regex) {
        Ok(plan) if plan.is_empty() => ui.error("Nothing would change."),
        Ok(plan) => ui.grep.write().review = Some(plan),
        Err(e) => ui.error(format!("cannot plan the replace: {e}")),
    }
}

/// Write the reviewed replace, then search again.
pub(crate) fn apply_replace(s: &Session, mut ui: Ui) {
    let Some(plan) = ui.grep.write().review.take() else {
        return;
    };
    let done = s.app.replace_in_files(&plan);
    let n = done.written.len();
    ui.toast(
        format!("Replaced in {n} {}", if n == 1 { "file" } else { "files" }),
        false,
    );
    for (path, why) in &done.skipped {
        ui.error(format!("{path} was not changed: {why}"));
    }
    run(s, ui);
}

/// Drop the planned replace.
pub(crate) fn cancel_replace(mut ui: Ui) {
    ui.grep.write().review = None;
}
