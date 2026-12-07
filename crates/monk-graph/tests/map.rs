//! Mind-map subgraph extraction against a real `relate` binary (skipped
//! when it is not installed).

use std::fs;
use std::process::Command;

use monk_graph::map::{self, MapOptions, NodeKind, Subgraph};
use monk_graph::{Relate, sync_vault};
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

/// Hub -> A -> C -> D, Hub -> B -> [[Ghost]], In -> Hub; A and B tagged.
fn graph() -> (tempfile::TempDir, Relate) {
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("vault");
    fs::create_dir_all(&v).unwrap();
    for (name, body) in [
        ("Hub", "[[A]] [[B]]"),
        ("A", "#alpha [[C]] ![[C]] and again [[C]]"),
        ("B", "#alpha [[Ghost]]"),
        ("C", "[[D]]"),
        ("D", "end"),
        ("In", "[[Hub]]"),
    ] {
        fs::write(v.join(format!("{name}.md")), body).unwrap();
    }
    let relate = Relate::new("relate", dir.path().join("graph"));
    sync_vault(&relate, &Vault::open(&v).unwrap().scan().unwrap().notes).unwrap();
    (dir, relate)
}

fn keys(g: &Subgraph) -> Vec<(&str, Option<u32>)> {
    g.nodes.iter().map(|n| (n.key.as_str(), n.depth)).collect()
}

fn edges(g: &Subgraph) -> Vec<(&str, &str, &str)> {
    g.edges
        .iter()
        .map(|e| (e.from.as_str(), e.to.as_str(), e.kind.as_str()))
        .collect()
}

#[test]
fn neighborhood_walks_both_directions_by_depth() {
    if !relate_available() {
        return;
    }
    let (_dir, relate) = graph();
    let opts = |depth| MapOptions {
        depth,
        ..MapOptions::default()
    };

    let g = map::neighborhood(&relate, "Hub", opts(1)).unwrap().unwrap();
    assert_eq!(g.center.as_deref(), Some("Hub"));
    assert_eq!(
        keys(&g),
        [
            ("Hub", Some(0)),
            ("A", Some(1)),
            ("B", Some(1)),
            ("In", Some(1))
        ]
    );
    assert_eq!(
        edges(&g),
        [
            ("Hub", "A", "link"),
            ("Hub", "B", "link"),
            ("In", "Hub", "link")
        ]
    );
    assert!(!g.truncated);

    let g = map::neighborhood(&relate, "Hub", opts(2)).unwrap().unwrap();
    assert_eq!(
        keys(&g)[4..],
        [("?Ghost", Some(2)), ("C", Some(2))],
        "missing targets are leaves"
    );
    // The link and the embed A -> C are both kept; the repeated link is not.
    assert!(edges(&g).contains(&("A", "C", "embed")));
    assert_eq!(
        edges(&g)
            .iter()
            .filter(|e| **e == ("A", "C", "link"))
            .count(),
        1
    );
    assert_eq!(g.nodes[4].kind, NodeKind::Missing);

    assert!(
        map::neighborhood(&relate, "Nope", opts(1))
            .unwrap()
            .is_none()
    );
}

#[test]
fn limit_keeps_the_closest_notes() {
    if !relate_available() {
        return;
    }
    let (_dir, relate) = graph();
    let g = map::neighborhood(
        &relate,
        "Hub",
        MapOptions {
            depth: 3,
            limit: 3,
            tags: false,
        },
    )
    .unwrap()
    .unwrap();
    assert!(g.truncated);
    assert_eq!(keys(&g), [("Hub", Some(0)), ("A", Some(1)), ("B", Some(1))]);
    assert!(
        g.edges.iter().all(|e| e.from != "In" && e.to != "C"),
        "no dangling edges"
    );
}

#[test]
fn tags_and_whole_vault() {
    if !relate_available() {
        return;
    }
    let (_dir, relate) = graph();
    let g = map::whole_vault(
        &relate,
        MapOptions {
            limit: 3,
            tags: true,
            ..MapOptions::default()
        },
    )
    .unwrap();
    assert!(g.truncated);
    // Most links first: A and C (4 each: A has three links to C), then Hub (3).
    let notes: Vec<_> = g
        .nodes
        .iter()
        .filter(|n| n.kind != NodeKind::Tag)
        .map(|n| n.key.as_str())
        .collect();
    assert_eq!(notes, ["A", "C", "Hub"]);
    assert!(
        g.nodes
            .iter()
            .any(|n| n.key == "#alpha" && n.kind == NodeKind::Tag)
    );
    assert!(edges(&g).contains(&("A", "#alpha", "tag")));
    assert!(g.center.is_none());
}
