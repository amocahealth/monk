//! Note types and typed properties in the graph, against a real `relate`
//! binary (skipped when it is not installed).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use monk_graph::{Relate, SyncReport, params, sync_vault};
use monk_vault::Vault;
use serde_json::{Value, json};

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

fn sync(relate: &Relate, vault: &Path) -> SyncReport {
    sync_vault(relate, &Vault::open(vault).unwrap().scan().unwrap().notes).unwrap()
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let p = root.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
}

fn rows(relate: &Relate, q: &str) -> Vec<Value> {
    relate
        .query(q, &params! {})
        .unwrap()
        .into_iter()
        .map(|r| Value::Object(r.into_iter().collect()))
        .collect()
}

#[test]
fn types_properties_and_ordered_links() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("vault");
    write(
        &v,
        &[
            (
                ".monk/types/Book.toml",
                "[properties]\nauthor = { type = \"link\", required = true }\nrating = \"number\"\n",
            ),
            (
                "Books/Dune.md",
                "---\ntype: book\nauthor: \"[[Frank Herbert]]\"\nrating: \"5\"\nfinished: 2026-11-28\nmeta: {a: 1}\n---\n# Dune\n",
            ),
            (
                "Shelf.md",
                "---\ntype: Collection\nitems:\n  - \"[[Dune]]\"\n  - \"[[Hyperion]]\"\n---\nSee [[Dune]].\n",
            ),
        ],
    );
    let relate = Relate::new("relate", dir.path().join("graph"));
    let first = sync(&relate, &v);
    assert_eq!(first.added, 2);

    let dune = rows(
        &relate,
        "MATCH (n:Note {id: 'Books/Dune'})-[:OF_TYPE]->(t:Type)
         RETURN t.name AS type, n.type AS prop, n.p_rating AS rating,
                n.p_finished AS finished, n.p_author AS author, n.p_meta AS meta",
    );
    assert_eq!(
        dune,
        [json!({
            "type": "Book",
            "prop": "Book",
            "rating": 5.0,
            "finished": "2026-11-28",
            "author": "Frank Herbert",
            "meta": "{\"a\":1}",
        })]
    );
    let links = rows(
        &relate,
        "MATCH (:Note {id: 'Shelf'})-[e:LINKS_TO]->(t)
         RETURN coalesce(t.id, t.name) AS target, e.via AS via, e.order AS ord
         ORDER BY via, ord",
    );
    assert_eq!(
        links,
        [
            json!({"target": "Books/Dune", "via": "items", "ord": 0}),
            json!({"target": "Hyperion", "via": "items", "ord": 1}),
            // Cypher sorts nulls last: the body link.
            json!({"target": "Books/Dune", "via": null, "ord": null}),
        ]
    );
    let types = rows(
        &relate,
        "MATCH (t:Type) RETURN t.name AS name ORDER BY name",
    );
    assert_eq!(
        types,
        [json!({"name": "Book"}), json!({"name": "Collection"})]
    );

    // Nothing changed: nothing is written.
    let again = sync(&relate, &v);
    assert_eq!((again.unchanged, again.updated), (2, 0));

    // types.json retypes `rating` without touching the note's file; a
    // property removed from the frontmatter leaves the node.
    write(
        &v,
        &[(".obsidian/types.json", r#"{"types": {"rating": "text"}}"#)],
    );
    let retyped = sync(&relate, &v);
    assert_eq!((retyped.updated, retyped.unchanged), (1, 1));
    let rating = rows(
        &relate,
        "MATCH (n:Note {id: 'Books/Dune'}) RETURN n.p_rating AS r",
    );
    assert_eq!(rating, [json!({"r": "5"})]);

    write(
        &v,
        &[
            ("Books/Dune.md", "---\nrating: 4\n---\n# Dune\n"),
            ("Shelf.md", "plain"),
        ],
    );
    sync(&relate, &v);
    let dune = rows(
        &relate,
        "MATCH (n:Note {id: 'Books/Dune'})
         RETURN n.p_finished AS finished, n.type AS type, n.p_rating AS rating,
                COUNT { (n)-[:OF_TYPE]->() } AS typed",
    );
    assert_eq!(
        dune,
        [json!({"finished": null, "type": null, "rating": "4", "typed": 0})]
    );
    assert!(rows(&relate, "MATCH (t:Type) RETURN t.name AS name").is_empty());
}

#[test]
fn research_relations_become_typed_edges() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("vault");
    write(
        &v,
        &[
            (
                ".monk/types/Evidence.toml",
                "[properties]\nsupports = { type = \"link\", multiple = true, relation = \"SUPPORTS\" }\nopposes = { type = \"link\", multiple = true, relation = \"OPPOSES\" }\n",
            ),
            ("Claim.md", "# Claim\n"),
            ("Other.md", "# Other\n"),
            ("Source.md", "---\ncitekey: doe2020\n---\n# Source\n"),
            (
                "Replay.md",
                "---\ntype: Evidence\nsupports:\n  - \"[[Claim]]\"\nopposes:\n  - \"[[Other]]\"\nsee: \"[[Claim]]\"\n---\nAs shown [@doe2020, p. 4], and [@nobody].\n",
            ),
        ],
    );
    let relate = Relate::new("relate", dir.path().join("graph"));
    sync(&relate, &v);
    let edges = |q: &str| rows(&relate, q);
    let typed = edges(
        "MATCH (a:Note {id: 'Replay'})-[r]->(b:Note)
         WHERE type(r) <> 'LINKS_TO'
         RETURN type(r) AS rel, b.id AS to, r.via AS via, r.locator AS locator
         ORDER BY rel",
    );
    assert_eq!(
        typed,
        vec![
            json!({"rel": "CITES", "to": "Source", "via": null, "locator": "p. 4"}),
            json!({"rel": "OPPOSES", "to": "Other", "via": "opposes", "locator": null}),
            json!({"rel": "SUPPORTS", "to": "Claim", "via": "supports", "locator": null}),
        ],
        "`see` declares no relation, and an unknown citekey makes no edge"
    );

    // Edited: the old typed edges go with the old text.
    write(
        &v,
        &[(
            "Replay.md",
            "---\ntype: Evidence\nopposes:\n  - \"[[Claim]]\"\n---\nNothing cited.\n",
        )],
    );
    sync(&relate, &v);
    let typed = edges(
        "MATCH (a:Note {id: 'Replay'})-[r]->(b:Note) WHERE type(r) <> 'LINKS_TO'
         RETURN type(r) AS rel, b.id AS to",
    );
    assert_eq!(typed, vec![json!({"rel": "OPPOSES", "to": "Claim"})]);
    // A second sync of the same vault changes nothing.
    let again = sync(&relate, &v);
    assert_eq!(again.updated + again.added, 0);
}
