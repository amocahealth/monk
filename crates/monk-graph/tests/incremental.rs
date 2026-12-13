//! The incremental edge rebuild must leave the same graph as a full one,
//! whatever happens to the vault. Random edits against a real `relate`
//! (skipped when it is not installed).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use monk_graph::vfs::LiveVault;
use monk_graph::{GraphState, Params, Relate, sync_state, sync_vault, sync_vault_full};
use monk_vault::Batch;
use monk_vault::Vault;

fn relate_available() -> bool {
    let ok = Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("skipping: `relate` not on PATH (install from https://relatedb.ai)");
    }
    ok
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const NAMES: &[&str] = &[
    "Alpha", "Beta", "Gamma", "Delta", "Echo", "Foxtrot", "Golf", "Hotel",
];
const FOLDERS: &[&str] = &["", "A/", "B/", "C/A/", "C/D/"];
/// How links name a folder: a full path or the last folder of a deeper one.
const LINK_FOLDERS: &[&str] = &["", "A/", "B/", "C/A/", "D/", "C/D/"];

/// A note body linking to a few names, by file name, path, alias or Markdown
/// link; sometimes with aliases and tags of its own.
fn body(rng: &mut Rng) -> String {
    let mut s = String::new();
    if rng.below(3) == 0 {
        s.push_str(&format!(
            "---\naliases: [{}]\ntags: [t{}]\n---\n",
            NAMES[rng.below(NAMES.len())],
            rng.below(3)
        ));
    }
    for _ in 0..1 + rng.below(5) {
        let name = NAMES[rng.below(NAMES.len())];
        let folder = LINK_FOLDERS[rng.below(LINK_FOLDERS.len())];
        match rng.below(7) {
            0 => s.push_str(&format!("[[{name}]] ")),
            1 => s.push_str(&format!("[[{folder}{name}#Part|x]] ")),
            2 => s.push_str(&format!("[m]({folder}{name}.md) ")),
            3 => s.push_str(&format!("[[{name}#^b{}]] ", rng.below(2))),
            // Headings (some repeated) and blocks other notes can reach.
            4 => s.push_str(&format!("\n# Part\n## Sub {}\n", rng.below(2))),
            5 => s.push_str(&format!("\nA block ^b{}\n", rng.below(2))),
            _ => s.push_str(&format!("#tag{} ", rng.below(4))),
        }
    }
    s.push_str(&format!("\nnoise {}\n", rng.next()));
    s
}

fn files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for f in FOLDERS {
        for n in NAMES {
            let rel = format!("{f}{n}.md");
            if root.join(&rel).exists() {
                out.push(rel);
            }
        }
    }
    out
}

/// One random change: create, edit, delete or move a note.
/// Change the vault at random; returns the vault paths touched, as the
/// watcher would report them.
fn mutate(root: &Path, rng: &mut Rng) -> Vec<String> {
    let existing = files(root);
    let random_path = |rng: &mut Rng| {
        format!(
            "{}{}.md",
            FOLDERS[rng.below(FOLDERS.len())],
            NAMES[rng.below(NAMES.len())]
        )
    };
    let op = if existing.is_empty() { 0 } else { rng.below(4) };
    match op {
        0 => {
            let rel = random_path(rng);
            let p = root.join(&rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body(rng)).unwrap();
            vec![rel]
        }
        1 => {
            let rel = existing[rng.below(existing.len())].clone();
            fs::write(root.join(&rel), body(rng)).unwrap();
            vec![rel]
        }
        2 => {
            let rel = existing[rng.below(existing.len())].clone();
            fs::remove_file(root.join(&rel)).unwrap();
            vec![rel]
        }
        _ => {
            let from = existing[rng.below(existing.len())].clone();
            let to = random_path(rng);
            if root.join(&to).exists() {
                return Vec::new();
            }
            fs::create_dir_all(root.join(&to).parent().unwrap()).unwrap();
            fs::rename(root.join(&from), root.join(&to)).unwrap();
            vec![from, to]
        }
    }
}

/// Every edge and node, as sorted text.
fn dump(relate: &Relate) -> Vec<String> {
    let rows = relate
        .query(
            "MATCH (a)-[r:LINKS_TO|TAGGED|REFERS_TO|HAS_HEADING|HAS_BLOCK|PARENT]->(b)
             RETURN coalesce(a.id, a.name) AS a, type(r) AS t, coalesce(b.id, '?' + b.name) AS b,
                    r.kind AS kind, r.heading AS heading, r.alias AS alias,
                    r.line AS line, r.section AS section",
            &Params::new(),
        )
        .unwrap();
    let mut out: Vec<String> = rows
        .iter()
        .map(|r| serde_json::to_string(r).unwrap())
        .collect();
    let nodes = relate
        .query(
            "MATCH (n) RETURN labels(n) AS l, coalesce(n.id, n.name) AS k, n.former_ids AS f,
                    n.line AS line, n.text AS text, n.level AS level",
            &Params::new(),
        )
        .unwrap();
    out.extend(nodes.iter().map(|r| serde_json::to_string(r).unwrap()));
    out.sort();
    out
}

#[test]
fn incremental_sync_matches_a_full_rebuild() {
    if !relate_available() {
        return;
    }
    for seed in [1u64, 7, 42, 2026] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        fs::create_dir_all(&root).unwrap();
        let incremental = Relate::new("relate", dir.path().join("inc"));
        let full = Relate::new("relate", dir.path().join("full"));
        // As the app and `monk watch` sync: one writer that keeps what the
        // graph holds instead of reading it each time (docs/adr/0034).
        let live = Relate::new("relate", dir.path().join("live"));
        let mut state = GraphState::default();
        // As above, but fed the watcher's batches: only the files named
        // are read again.
        let projected = Relate::new("relate", dir.path().join("projected"));
        let vault = Vault::open(&root).unwrap();
        let (mut live_vault, _) = LiveVault::load(&vault, &projected, 0).unwrap();
        let mut rng = Rng(seed);
        for step in 0..25 {
            // Sometimes several changes land in one sync, as with `watch`.
            let mut batch = Batch::default();
            for _ in 0..1 + rng.below(3) {
                batch
                    .paths
                    .extend(mutate(&root, &mut rng).into_iter().map(Into::into));
            }
            let d = live_vault.apply(&vault, &projected, &batch, 0).unwrap();
            assert!(
                !d.rescanned,
                "seed {seed} step {step}: a file batch rescanned"
            );
            let notes = Vault::open(&root).unwrap().scan().unwrap().notes;
            let a = sync_vault(&incremental, &notes).unwrap();
            let b = sync_vault_full(&full, &notes).unwrap();
            let c = sync_state(&live, &notes, &[], false, &mut state).unwrap();
            assert_eq!(a, b, "seed {seed} step {step}: reports differ");
            assert_eq!(
                a.renamed, c.renamed,
                "seed {seed} step {step}: live renames differ"
            );
            assert_eq!(
                dump(&live),
                dump(&full),
                "seed {seed} step {step}: live graph differs"
            );
            assert_eq!(d.report.renamed, a.renamed, "seed {seed} step {step}");
            assert_eq!(
                dump(&projected),
                dump(&full),
                "seed {seed} step {step}: projected graph differs"
            );
            assert_eq!(
                live_vault.notes(),
                notes.as_slice(),
                "seed {seed} step {step}"
            );
            assert_eq!(
                dump(&incremental),
                dump(&full),
                "seed {seed} step {step}: graphs differ"
            );
        }
    }
}

#[test]
fn a_kept_state_survives_another_writer() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    fs::create_dir_all(&root).unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let full = Relate::new("relate", dir.path().join("full"));
    let mut state = GraphState::default();
    fs::write(root.join("A.md"), "[[B]]").unwrap();
    fs::write(root.join("B.md"), "b").unwrap();
    let scan = |root: &Path| Vault::open(root).unwrap().scan().unwrap().notes;
    sync_state(&relate, &scan(&root), &[], false, &mut state).unwrap();
    // Another process (a `monk` command through the app's server) syncs a
    // rename the kept state does not know of.
    fs::rename(root.join("B.md"), root.join("C.md")).unwrap();
    sync_vault(&relate, &scan(&root)).unwrap();
    fs::write(root.join("A.md"), "[[C]]").unwrap();
    let r = sync_state(&relate, &scan(&root), &[], false, &mut state).unwrap();
    assert!(r.renamed.is_empty(), "the rename was synced already: {r:?}");
    sync_vault_full(&full, &scan(&root)).unwrap();
    // Only the node's history differs: `full` never saw B.
    let strip = |d: Vec<String>| -> Vec<String> {
        d.into_iter()
            .map(|l| l.replace(r#"["B"]"#, "null"))
            .collect()
    };
    assert_eq!(strip(dump(&relate)), dump(&full));
}
