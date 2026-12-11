//! Chunks, semantic search and link suggestions against a real `relate`
//! (skipped without it), with the built-in hashed embedder.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::process::Command;

use monk_embed::Hashed;
use monk_graph::semantic::{self, ChunkReport};
use monk_graph::{Relate, index_vault, params};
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

fn count(relate: &Relate, q: &str) -> u64 {
    relate.query(q, &params! {}).unwrap()[0]["n"]
        .as_u64()
        .unwrap()
}

#[test]
fn chunks_sync_search_and_suggest() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    fs::create_dir_all(root.join(".monk")).unwrap();
    let w = |p: &str, t: &str| fs::write(root.join(p), t).unwrap();
    w(
        "Dune.md",
        "# Dune\nArrakis is a desert planet where the spice melange is mined.\n\n## Fremen\nThe Fremen ride sandworms across the desert.\n",
    );
    w(
        "Arrakis.md",
        "# Arrakis\nA desert planet. Spice melange comes from its sand and sandworms.\n",
    );
    w(
        "Bread.md",
        "# Bread\nSourdough needs flour, water, salt and a starter.\n\nSee [[Baking]].\n",
    );
    w(
        "Baking.md",
        "# Baking\nFlour, water, salt and a sourdough starter make bread.\n",
    );
    let vault = Vault::open(&root).unwrap();
    let relate = Relate::new("relate", root.join(".monk/graph"));
    let notes = index_vault(&vault, &relate, 0).unwrap().notes;
    let emb = Hashed::new(256);

    let first = semantic::sync_chunks(&relate, &notes, &emb, 1200).unwrap();
    assert!(first.rebuilt);
    assert_eq!(first.embedded, 5);
    assert_eq!(
        count(
            &relate,
            "MATCH (:Note)-[:HAS_CHUNK]->(c:Chunk) RETURN count(c) AS n"
        ),
        5
    );
    // Nothing changed: nothing is embedded again.
    let again = semantic::sync_chunks(&relate, &notes, &emb, 1200).unwrap();
    assert_eq!(
        again,
        ChunkReport {
            embedded: 0,
            kept: 5,
            removed: 0,
            rebuilt: false
        }
    );

    // The planted near-duplicate comes first.
    let ro = relate.clone().read_only();
    let hits = semantic::search(&ro, &emb, "sandworms on a desert planet", 3).unwrap();
    assert_eq!(hits[0].path, "Arrakis.md", "{hits:?}");
    assert_eq!(hits[1].path, "Dune.md");
    assert!(hits[0].score > hits[2].score);
    let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids.len(), 3, "one hit per note");
    assert!(
        semantic::search(&ro, &emb, "the and of", 3)
            .unwrap()
            .is_empty()
    );

    // Another model must not be compared with these vectors.
    let other = Hashed::new(64);
    let e = semantic::search(&ro, &other, "desert", 3).unwrap_err();
    assert!(e.to_string().contains("monk index"), "{e}");

    // Edit one note, remove another: only that note's chunks change.
    w(
        "Dune.md",
        "# Dune\nArrakis is a desert planet where the spice melange is mined.\n\n## Fremen\nThe Fremen ride giant sandworms.\n",
    );
    fs::remove_file(root.join("Bread.md")).unwrap();
    let notes = index_vault(&vault, &relate, 0).unwrap().notes;
    let r = semantic::sync_chunks(&relate, &notes, &emb, 1200).unwrap();
    assert_eq!((r.embedded, r.kept, r.removed), (1, 3, 1), "{r:?}");
    assert_eq!(count(&relate, "MATCH (c:Chunk) RETURN count(c) AS n"), 4);

    // Suggestions: Dune and Arrakis are alike and unlinked.
    w(
        "Bread.md",
        "# Bread\nSourdough needs flour, water, salt and a starter.\n\nSee [[Baking]].\n",
    );
    let notes = index_vault(&vault, &relate, 0).unwrap().notes;
    semantic::sync_chunks(&relate, &notes, &emb, 1200).unwrap();
    let n = semantic::suggest_links(&relate, 0.6, 3).unwrap();
    let s = semantic::suggestions(&relate).unwrap();
    assert_eq!(n, s.len());
    assert_eq!(
        (s[0].from.as_str(), s[0].to.as_str()),
        ("Arrakis", "Dune"),
        "{s:?}"
    );
    assert!(
        !s.iter()
            .any(|x| [x.from.as_str(), x.to.as_str()] == ["Baking", "Bread"]),
        "linked notes are not suggested"
    );
    // Numbers are ranks: settling one does not move the others.
    assert_eq!(
        s.iter().map(|x| x.rank).collect::<Vec<_>>(),
        (1..=s.len()).collect::<Vec<_>>()
    );
    let second = s.get(1).cloned();
    // A dismissed pair is not suggested again.
    semantic::settle_suggestions(&relate, &[("Arrakis".into(), "Dune".into())], "dismissed")
        .unwrap();
    let first = semantic::suggestion(&relate, 1).unwrap().unwrap();
    assert_eq!(
        (first.from.as_str(), first.status.as_str()),
        ("Arrakis", "dismissed")
    );
    assert_eq!(semantic::suggestion(&relate, 2).unwrap(), second);
    assert!(
        semantic::suggestions(&relate)
            .unwrap()
            .iter()
            .all(|x| x.rank != 1)
    );
    semantic::suggest_links(&relate, 0.6, 3).unwrap();
    assert!(
        !semantic::suggestions(&relate)
            .unwrap()
            .iter()
            .any(|x| x.from == "Arrakis" && x.to == "Dune")
    );

    // Lines are file lines, and follow an edit above an unchanged chunk.
    let line = |id: &str| {
        relate
            .query(
                "MATCH (c:Chunk {id: $id}) RETURN c.line AS n",
                &params! {"id" => id},
            )
            .unwrap()[0]["n"]
            .as_u64()
            .unwrap()
    };
    let fremen = line("Dune#1");
    w(
        "Dune.md",
        "---\ntags: [book]\n---\n# Dune\nArrakis is a desert planet where the spice melange is mined.\n\n## Fremen\nThe Fremen ride giant sandworms.\n",
    );
    let notes = index_vault(&vault, &relate, 0).unwrap().notes;
    let r = semantic::sync_chunks(&relate, &notes, &emb, 1200).unwrap();
    assert_eq!((r.embedded, r.removed), (0, 0), "{r:?}");
    assert_eq!(line("Dune#1"), fremen + 3);
    assert_eq!(line("Dune#0"), 5, "the line after `# Dune`");

    // A new model rebuilds every chunk.
    let r = semantic::sync_chunks(&relate, &notes, &other, 1200).unwrap();
    assert!(r.rebuilt && r.embedded == 5 && r.kept == 0, "{r:?}");
    assert_eq!(
        semantic::embedded_with(&relate).unwrap(),
        Some(("hash-64".into(), 64))
    );
}
