//! `monk import dataview` on a copy of the example vault: a converted
//! query gives the rows a hand-written base gives, and applying the plan is
//! a reviewed, history-backed write.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use monk_vault::Vault;
use monk_vault::base::{Clock, parse_base};
use monk_vault::history::History;
use monk_vault::import::dataview::convert_query;

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &dest);
        } else {
            fs::copy(e.path(), dest).unwrap();
        }
    }
}

fn clock() -> Clock {
    Clock {
        today: "2026-12-12".into(),
        now_ms: 0,
    }
}

fn names(r: &monk_vault::base::BaseResult) -> Vec<String> {
    r.rows.iter().map(|r| r.title.clone()).collect()
}

#[test]
fn converted_queries_give_the_rows_of_a_hand_written_base() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/vault");
    let notes = Vault::open(root).unwrap().scan().unwrap().notes;
    let converted = convert_query(
        "TABLE rating, status\nFROM #book AND \"Books\"\nWHERE rating >= 4\nSORT rating DESC, file.name ASC",
    )
    .unwrap();
    let by_hand = "filters:\n  and:\n    - file.hasTag(\"book\")\n    - file.inFolder(\"Books\")\n    - 'rating >= 4'\n\
                   views:\n  - type: table\n    sort:\n      - property: rating\n        direction: DESC\n      - property: file.basename\n        direction: ASC\n";
    let a = parse_base(&converted)
        .unwrap()
        .run(0, &notes, &clock(), None)
        .unwrap();
    let b = parse_base(by_hand)
        .unwrap()
        .run(0, &notes, &clock(), None)
        .unwrap();
    assert_eq!(names(&a), names(&b));
    assert_eq!(names(&a), ["Dune", "The Left Hand of Darkness", "Hyperion"]);
    let cols: Vec<_> = a.columns.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(cols, ["file.name", "note.rating", "note.status"]);
}

#[test]
fn applying_the_plan_rewrites_blocks_and_keeps_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    copy(
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/vault")),
        &root,
    );
    fs::write(
        root.join("Shelf.md"),
        "# Shelf\n\n```dataview\nLIST FROM #book WHERE status = \"done\"\n```\n\n```dataview\nTASK FROM \"Tasks\"\n```\n",
    )
    .unwrap();
    let vault = Vault::open(&root).unwrap();
    let notes = vault.scan().unwrap().notes;
    let plan = vault.plan_dataview(&notes, None, false).unwrap();
    assert_eq!(plan.converted, 1);
    assert_eq!(plan.patches.len(), 1);
    assert_eq!(plan.skipped.len(), 1);
    assert_eq!(
        (plan.skipped[0].path.as_str(), plan.skipped[0].line),
        ("Shelf.md", 7)
    );
    // A folder elsewhere plans nothing.
    assert!(
        vault
            .plan_dataview(&notes, Some("Books"), false)
            .unwrap()
            .patches
            .is_empty()
    );

    let before = fs::read_to_string(root.join("Shelf.md")).unwrap();
    vault.apply_patch(&plan.patches[0]).unwrap();
    let after = fs::read_to_string(root.join("Shelf.md")).unwrap();
    assert!(after.contains("```base\n"), "{after}");
    assert!(after.contains("TASK FROM"), "the TASK query is left alone");
    let history = History::new(&root);
    let hash = history.latest("Shelf.md").unwrap().expect("a snapshot");
    assert_eq!(
        String::from_utf8(history.read(&hash).unwrap()).unwrap(),
        before,
        "the old version is in history"
    );
    // The new block runs, with the note as `this`, and lists the done books.
    let notes = vault.scan().unwrap().notes;
    let shelf = notes.iter().find(|n| n.path == "Shelf.md").unwrap();
    let r = parse_base(&shelf.base_blocks[0])
        .unwrap()
        .run(0, &notes, &clock(), Some(shelf))
        .unwrap();
    assert_eq!(names(&r), ["Dune", "The Left Hand of Darkness"]);
}
