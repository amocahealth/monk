//! The incremental edge rebuild must leave the same graph as a full one,
//! whatever happens to the vault. Random edits against a real `relate`
//! (skipped when it is not installed).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use monk_graph::{Params, Relate, sync_vault, sync_vault_full};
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
    for _ in 0..1 + rng.below(4) {
        let name = NAMES[rng.below(NAMES.len())];
        let folder = LINK_FOLDERS[rng.below(LINK_FOLDERS.len())];
        match rng.below(4) {
            0 => s.push_str(&format!("[[{name}]] ")),
            1 => s.push_str(&format!("[[{folder}{name}#Part|x]] ")),
            2 => s.push_str(&format!("[m]({folder}{name}.md) ")),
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
fn mutate(root: &Path, rng: &mut Rng) {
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
            let p = root.join(random_path(rng));
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body(rng)).unwrap();
        }
        1 => {
            let p = root.join(&existing[rng.below(existing.len())]);
            fs::write(p, body(rng)).unwrap();
        }
        2 => {
            fs::remove_file(root.join(&existing[rng.below(existing.len())])).unwrap();
        }
        _ => {
            let from = root.join(&existing[rng.below(existing.len())]);
            let to = root.join(random_path(rng));
            if !to.exists() {
                fs::create_dir_all(to.parent().unwrap()).unwrap();
                fs::rename(from, to).unwrap();
            }
        }
    }
}

/// Every edge and node, as sorted text.
fn dump(relate: &Relate) -> Vec<String> {
    let rows = relate
        .query(
            "MATCH (a:Note)-[r:LINKS_TO|TAGGED]->(b)
             RETURN a.id AS a, type(r) AS t, coalesce(b.id, '?' + b.name) AS b,
                    r.kind AS kind, r.heading AS heading, r.alias AS alias",
            &Params::new(),
        )
        .unwrap();
    let mut out: Vec<String> = rows
        .iter()
        .map(|r| serde_json::to_string(r).unwrap())
        .collect();
    let nodes = relate
        .query(
            "MATCH (n) RETURN labels(n) AS l, coalesce(n.id, n.name) AS k, n.former_ids AS f",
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
        let mut rng = Rng(seed);
        for step in 0..25 {
            // Sometimes several changes land in one sync, as with `watch`.
            for _ in 0..1 + rng.below(3) {
                mutate(&root, &mut rng);
            }
            let notes = Vault::open(&root).unwrap().scan().unwrap().notes;
            let a = sync_vault(&incremental, &notes).unwrap();
            let b = sync_vault_full(&full, &notes).unwrap();
            assert_eq!(a, b, "seed {seed} step {step}: reports differ");
            assert_eq!(
                dump(&incremental),
                dump(&full),
                "seed {seed} step {step}: graphs differ"
            );
        }
    }
}
