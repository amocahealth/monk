//! Real filesystem events through the platform watcher.
//!
//! Timings leave slack for slow CI runners: writes in a burst are 30 ms
//! apart while the quiet window is 400 ms.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use monk_vault::{Debounce, VaultWatcher};

const FAST: Debounce = Debounce {
    quiet: Duration::from_millis(400),
    max_wait: Duration::from_secs(3),
};
const IDLE: Option<Duration> = Some(Duration::from_secs(5));

fn vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".monk/graph")).unwrap();
    fs::create_dir_all(dir.path().join("Projects")).unwrap();
    dir
}

#[test]
fn a_burst_of_saves_is_one_batch() {
    let dir = vault();
    let watcher = VaultWatcher::new(dir.path()).unwrap();
    let root = dir.path().to_path_buf();
    thread::spawn(move || {
        for i in 0..5 {
            fs::write(root.join("A.md"), format!("# A {i}")).unwrap();
            thread::sleep(Duration::from_millis(30));
        }
        fs::write(root.join("Projects/B.md"), "# B").unwrap();
    });

    let batch = watcher.next_batch(FAST, IDLE).unwrap().expect("a batch");
    let paths: Vec<_> = batch.paths.iter().cloned().collect();
    assert_eq!(
        paths,
        [PathBuf::from("A.md"), PathBuf::from("Projects/B.md")]
    );

    // Everything was absorbed: nothing is left over for a second batch.
    let leftover = watcher
        .next_batch(FAST, Some(Duration::from_millis(800)))
        .unwrap();
    assert_eq!(leftover, None);
}

#[test]
fn state_writes_and_attachment_edits_are_ignored() {
    let dir = vault();
    fs::write(dir.path().join("image.png"), [1u8, 2, 3]).unwrap();
    let watcher = VaultWatcher::new(dir.path()).unwrap();
    // What `relate` does on every sync: must never wake the watcher, or
    // `monk watch` would re-index itself forever.
    fs::write(dir.path().join(".monk/graph/manifest.json"), "{}").unwrap();
    fs::write(dir.path().join(".monk/graph/Note.md"), "x").unwrap();
    // New bytes in an attachment that exists change no link (one that
    // comes or goes does: `attachments_count_when_they_come_and_go`).
    fs::write(dir.path().join("image.png"), [4u8, 5, 6]).unwrap();
    let batch = watcher
        .next_batch(FAST, Some(Duration::from_millis(1000)))
        .unwrap();
    assert_eq!(batch, None);
}

#[test]
fn deleting_a_note_is_a_change() {
    let dir = vault();
    fs::write(dir.path().join("Gone.md"), "bye").unwrap();
    let watcher = VaultWatcher::new(dir.path()).unwrap();
    fs::remove_file(dir.path().join("Gone.md")).unwrap();
    let batch = watcher.next_batch(FAST, IDLE).unwrap().expect("a batch");
    assert!(batch.paths.contains(&PathBuf::from("Gone.md")));
}

#[test]
fn max_wait_bounds_a_never_ending_stream() {
    let dir = vault();
    let watcher = VaultWatcher::new(dir.path()).unwrap();
    let root = dir.path().to_path_buf();
    let stop = Instant::now() + Duration::from_secs(3);
    thread::spawn(move || {
        while Instant::now() < stop {
            fs::write(root.join("Busy.md"), "tick").unwrap();
            thread::sleep(Duration::from_millis(50));
        }
    });
    let debounce = Debounce {
        quiet: Duration::from_millis(300),
        max_wait: Duration::from_millis(700),
    };
    let started = Instant::now();
    let batch = watcher.next_batch(debounce, IDLE).unwrap();
    let took = started.elapsed();
    assert!(batch.is_some());
    assert!(
        took < Duration::from_millis(1800),
        "batch took {took:?}, max_wait not honoured"
    );
}
