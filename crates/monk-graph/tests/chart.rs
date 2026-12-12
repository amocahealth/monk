//! ` ```chart ` blocks with Cypher, against a real `relate` (skipped
//! without it): rows become chart data, and a write is refused because the
//! handle is read-only.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::process::Command;

use monk_graph::chart::{ChartError, run_block};
use monk_graph::{Relate, sync_vault};
use monk_vault::Vault;
use monk_vault::base::Clock;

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

fn clock() -> Clock {
    Clock {
        today: "2026-12-12".into(),
        now_ms: 0,
    }
}

#[test]
fn cypher_charts_are_read_only() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir_all(&vault).unwrap();
    fs::write(vault.join("A.md"), "---\ntype: Claim\n---\n[[B]] #x").unwrap();
    fs::write(vault.join("B.md"), "---\ntype: Source\n---\n[[A]]").unwrap();
    fs::write(vault.join("C.md"), "---\ntype: Claim\n---\nplain").unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let notes = Vault::open(&vault).unwrap().scan().unwrap().notes;
    sync_vault(&relate, &notes).unwrap();

    let block = "cypher: MATCH (n:Note) WHERE n.type IS NOT NULL RETURN n.type AS type\nchart: pie\nx: type\n";
    let run = run_block(block, &notes, &clock(), None, Some(&relate), 100).unwrap();
    assert_eq!(run.data.categories, ["Claim", "Source"]);
    assert_eq!(run.data.series[0].values, [Some(2.0), Some(1.0)]);
    assert!(run.base.is_none() && !run.cut);

    // Parameters are values, never pasted into the statement.
    let block = "cypher: MATCH (n:Note) WHERE n.type = $t RETURN n.title AS title\nparams: {t: Claim}\nchart: stat\n";
    let run = run_block(block, &notes, &clock(), None, Some(&relate), 100).unwrap();
    assert_eq!(run.data.stats[0].value, Some(2.0));

    // Rows past the cap are left out, and the run says so.
    let block = "cypher: MATCH (n:Note) RETURN n.title AS t\nchart: bar\nx: t\n";
    let run = run_block(block, &notes, &clock(), None, Some(&relate), 2).unwrap();
    assert!(run.cut);
    assert_eq!(run.data.rows, 2);

    // A write in a chart block fails: the handle is read-only.
    let block = "cypher: |\n  CREATE (n:Note {id: 'evil'}) RETURN n.id AS id\nchart: bar\nx: id\n";
    let err = run_block(block, &notes, &clock(), None, Some(&relate), 100).unwrap_err();
    assert!(matches!(err, ChartError::Graph(_)), "{err}");
    let ro = relate.clone().read_only();
    let rows = ro
        .query("MATCH (n:Note {id: 'evil'}) RETURN n", &Default::default())
        .unwrap();
    assert!(rows.is_empty(), "nothing was written");

    // Without a graph, a Cypher chart says what it needs.
    let err = run_block(block, &notes, &clock(), None, None, 100).unwrap_err();
    assert!(matches!(err, ChartError::NoGraph));
}
