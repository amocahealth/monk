//! Indexing benchmark on a synthetic 10k-note vault (PLAN.md phase 1
//! targets: full index under 5 s, no-op re-index under 1 s).
//!
//! Ignored by default; run it with
//! `cargo test --release -p monk-graph --test bench_10k -- --ignored --nocapture`.
//! Set `MONK_BENCH_NOTES` to change the vault size, and `MONK_BENCH_SERVE=1`
//! to run every write through a long-lived `relate serve`, as the app does.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use monk_graph::{Relate, index_vault};
use monk_vault::Vault;

const WORDS: &[&str] = &[
    "graph", "note", "idea", "link", "vault", "memory", "draft", "plan", "review", "garden",
    "system", "concept", "project", "reading", "question", "answer", "source", "summary",
];

/// A deterministic vault: folders of notes with frontmatter, tags, aliases,
/// wikilinks to other notes (some missing, some by alias) and Markdown links.
fn generate(root: &Path, n: usize) {
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..n {
        let folder = format!("F{:02}", i % 50);
        let dir = root.join(&folder);
        fs::create_dir_all(&dir).unwrap();
        let mut body = format!(
            "---\ntags: [t{}, area/{}]\naliases: [Alias {i}]\nstatus: s{}\n---\n# Note {i}\n\n",
            i % 40,
            i % 7,
            i % 3
        );
        for p in 0..4 {
            for _ in 0..30 {
                body.push_str(WORDS[(next() % WORDS.len() as u64) as usize]);
                body.push(' ');
            }
            let target = next() as usize % (n + n / 20); // ~5% missing
            match p {
                0 => body.push_str(&format!("[[Note {target}]]")),
                1 => body.push_str(&format!("[[Alias {target}|see]]")),
                2 => body.push_str(&format!("[md](F{:02}/Note%20{target}.md)", target % 50)),
                _ => body.push_str(&format!("#inline{} [[Note {target}#Part]]", target % 11)),
            }
            body.push_str("\n\n");
        }
        fs::write(dir.join(format!("Note {i}.md")), body).unwrap();
    }
}

fn time<T>(what: &str, f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let out = f();
    let took = start.elapsed();
    println!("{what:<28} {:>8.2} s", took.as_secs_f64());
    (out, took)
}

#[test]
#[ignore = "benchmark; run with --ignored --nocapture"]
fn index_10k_notes() {
    if !Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("skipping: `relate` not on PATH");
        return;
    }
    let n: usize = std::env::var("MONK_BENCH_NOTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    let dir = tempfile::tempdir().unwrap();
    // `MONK_BENCH_DIR=<path>` keeps the vault and store there for profiling.
    let base = std::env::var_os("MONK_BENCH_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dir.path().to_owned());
    let root = base.join("vault");
    time("generate", || generate(&root, n));
    let vault = Vault::open(&root).unwrap();
    let relate = Relate::new("relate", base.join("graph"));
    let _server = std::env::var_os("MONK_BENCH_SERVE").map(|_| {
        fs::create_dir_all(base.join("graph")).unwrap();
        monk_graph::serve::Server::start(Path::new("relate"), &base.join("graph")).unwrap()
    });

    let (_, scan) = time("scan only", || vault.scan().unwrap());
    let (o, full) = time("full index (empty store)", || {
        index_vault(&vault, &relate, 0).unwrap()
    });
    assert_eq!(o.report.added, n);
    println!(
        "  {} links, {} missing, {} tags",
        o.report.links, o.report.missing_links, o.report.tags
    );

    let (o, noop) = time("no-op re-index", || {
        index_vault(&vault, &relate, 0).unwrap()
    });
    assert_eq!(o.report.unchanged, n);

    let p = root.join("F00/Note 0.md");
    let text = fs::read_to_string(&p).unwrap();
    fs::write(&p, format!("{text}\nOne more line [[Note 1]].\n")).unwrap();
    let (o, one) = time("one note edited", || {
        index_vault(&vault, &relate, 0).unwrap()
    });
    assert_eq!(o.report.updated, 1);

    // What the app does on each save: one changed note, synced at once.
    let edits = 20;
    let (_, many) = time("20 single-note edits", || {
        for i in 0..edits {
            fs::write(&p, format!("{text}\nEdit {i} links [[Note {i}]].\n")).unwrap();
            index_vault(&vault, &relate, 0).unwrap();
        }
    });
    println!(
        "  {:.0} ms per edit",
        many.as_secs_f64() * 1000.0 / edits as f64
    );

    // The live projector (docs/adr/0034): the vault kept parsed, and each
    // save synced as one file.
    let (mut live, _) = monk_graph::vfs::LiveVault::load(&vault, &relate, 0).unwrap();
    let batch = monk_vault::Batch {
        paths: [std::path::PathBuf::from("F00/Note 0.md")].into(),
        rescan: false,
    };
    let (_, live_many) = time("20 single-note edits (live)", || {
        for i in 0..edits {
            fs::write(&p, format!("{text}\nLive {i} links [[Note {i}#Part]].\n")).unwrap();
            let o = live.apply(&vault, &relate, &batch, 0).unwrap();
            assert_eq!(o.report.updated, 1);
        }
    });
    let live_ms = live_many.as_secs_f64() * 1000.0 / edits as f64;
    println!(
        "  {live_ms:.0} ms per edit (target 300 ms: {})",
        if live_ms <= 300.0 { "met" } else { "MISSED" }
    );

    // A Cypher write planned as a file edit (docs/vfs.md): stamped, run and
    // rolled back in one transaction over the whole graph.
    let (plan, _) = time("write-back plan (dry run)", || {
        monk_graph::vfs::plan_write(
            &vault,
            live.notes(),
            live.files(),
            &relate,
            "MATCH (n:Note {id: 'F00/Note 0'}) SET n.p_status = 'done'",
            &monk_graph::Params::new(),
        )
        .unwrap()
    });
    assert!(plan.is_applicable(), "{:?}", plan.refused);

    println!(
        "targets: full < 5 s ({}), no-op < 1 s ({}); one edit {:.2} s; scan {:.2} s",
        if full.as_secs_f64() < 5.0 {
            "met"
        } else {
            "MISSED"
        },
        if noop.as_secs_f64() < 1.0 {
            "met"
        } else {
            "MISSED"
        },
        one.as_secs_f64(),
        scan.as_secs_f64()
    );
}
