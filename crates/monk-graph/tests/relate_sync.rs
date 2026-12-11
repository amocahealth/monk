//! End-to-end tests against a real `relate` binary. Skipped (with a note)
//! when `relate` is not on PATH, so `cargo test` works on a fresh machine.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::process::Command;

use monk_graph::{Relate, queries, sync_vault};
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

#[test]
fn sync_is_incremental_and_tracks_links() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir_all(&vault).unwrap();
    fs::write(vault.join("A.md"), "# A\n[[B]] [[Ghost]] #topic").unwrap();
    fs::write(vault.join("B.md"), "# B\nplain").unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let scan = || Vault::open(&vault).unwrap().scan().unwrap().notes;

    let r = sync_vault(&relate, &scan()).unwrap();
    assert_eq!((r.added, r.updated, r.unchanged, r.removed), (2, 0, 0, 0));
    assert_eq!((r.links, r.missing_links, r.tags), (1, 1, 1));

    let r = sync_vault(&relate, &scan()).unwrap();
    assert_eq!(
        (r.added, r.updated, r.unchanged),
        (0, 0, 2),
        "unchanged files are skipped"
    );

    // Creating Ghost.md resolves A's dangling link without touching A.md.
    fs::write(vault.join("Ghost.md"), "boo").unwrap();
    fs::remove_file(vault.join("B.md")).unwrap();
    let r = sync_vault(&relate, &scan()).unwrap();
    assert_eq!((r.added, r.removed, r.unchanged), (1, 1, 1));

    let links = queries::links(&relate, "A").unwrap();
    assert_eq!(
        links.outgoing,
        [("B".to_owned(), false), ("Ghost".to_owned(), true)]
    );
    assert_eq!(queries::links(&relate, "Ghost").unwrap().backlinks, ["A"]);

    let stats = queries::stats(&relate).unwrap();
    assert_eq!(stats["notes"], 2);
    assert_eq!(stats["missing"], 1);

    assert_eq!(
        queries::find_note(&relate, "ghost").unwrap().as_deref(),
        Some("Ghost")
    );
    let hits = queries::search(&relate, "boo", 5).unwrap();
    assert_eq!(hits.first().map(|h| h.0.as_str()), Some("Ghost"));
}

#[test]
fn query_errors_carry_relate_codes() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let err = relate
        .query("MATCH (n RETURN n", &Default::default())
        .unwrap_err();
    assert!(
        matches!(&err, monk_graph::GraphError::Query { code, .. } if code == "validation_error"),
        "{err}"
    );
    let missing = Relate::new("definitely-not-relate", dir.path().join("g"));
    assert!(matches!(
        missing.version(),
        Err(monk_graph::GraphError::NotInstalled(_))
    ));
}

#[test]
fn read_only_handle_rejects_writes() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    sync_vault(&relate, &[]).unwrap();
    let ro = relate.clone().read_only();
    assert!(ro.query("RETURN 1 AS one", &Default::default()).is_ok());
    assert!(ro.query("CREATE (:X)", &Default::default()).is_err());
}

fn edges(relate: &Relate) -> Vec<String> {
    let mut out: Vec<String> = relate
        .query(
            "MATCH (a:Note)-[:LINKS_TO]->(b) RETURN a.id AS a, coalesce(b.id, '?' + b.name) AS b",
            &monk_graph::Params::new(),
        )
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{} -> {}",
                r["a"].as_str().unwrap(),
                r["b"].as_str().unwrap()
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn a_graph_from_another_index_version_is_rebuilt() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir_all(&vault).unwrap();
    fs::write(vault.join("A.md"), "[[B]]").unwrap();
    fs::write(vault.join("B.md"), "b").unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let scan = || Vault::open(&vault).unwrap().scan().unwrap().notes;
    assert!(sync_vault(&relate, &scan()).unwrap().rebuilt, "a new store");
    assert!(!sync_vault(&relate, &scan()).unwrap().rebuilt);

    // An older Monk read A differently; A's file has not changed since.
    relate
        .query(
            "MATCH (a:Note {id: 'A'})-[e:LINKS_TO]->() DELETE e
             WITH count(*) AS gone MATCH (m:Meta {key: 'index'}) SET m.version = 1",
            &monk_graph::Params::new(),
        )
        .unwrap();
    assert!(edges(&relate).is_empty());
    let r = sync_vault(&relate, &scan()).unwrap();
    assert!(r.rebuilt);
    assert_eq!((r.unchanged, r.added), (2, 0));
    assert_eq!(edges(&relate), ["A -> B"]);
}

#[test]
fn an_empty_vault_still_gets_its_indexes() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    sync_vault(&relate, &[]).unwrap();
    assert!(queries::search(&relate, "anything", 5).unwrap().is_empty());
}

#[test]
fn names_with_md_inside_are_tracked_incrementally() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir_all(&vault).unwrap();
    fs::write(vault.join("A.md"), "[[notes.md.md]] [[spec.md.md]]").unwrap();
    fs::write(vault.join("notes.md.md"), "n").unwrap();
    fs::write(vault.join("B.md"), "---\naliases: [spec.md]\n---\nb").unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let scan = || Vault::open(&vault).unwrap().scan().unwrap().notes;
    sync_vault(&relate, &scan()).unwrap();
    assert_eq!(edges(&relate), ["A -> B", "A -> notes.md"]);

    fs::remove_file(vault.join("notes.md.md")).unwrap();
    fs::write(vault.join("B.md"), "b").unwrap();
    sync_vault(&relate, &scan()).unwrap();
    let incremental = edges(&relate);
    monk_graph::sync_vault_full(&relate, &scan()).unwrap();
    assert_eq!(incremental, edges(&relate));
    assert_eq!(incremental, ["A -> ?notes.md.md", "A -> ?spec.md.md"]);
}

#[test]
fn the_sync_lock_is_kept_out_of_git() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".monk")).unwrap();
    fs::write(dir.path().join(".monk/.gitignore"), "graph/").unwrap();
    let lock = monk_graph::sync_lock(dir.path());
    assert!(lock.is_some());
    drop(lock);
    let _again = monk_graph::sync_lock(dir.path()).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join(".monk/.gitignore")).unwrap(),
        "graph/\nsync.lock\n"
    );
}

#[test]
fn base_blocks_are_stored_on_their_note() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir_all(&vault).unwrap();
    fs::write(
        vault.join("Shelf.md"),
        "# Shelf\n```base\nfilters: 'file.hasLink(this.file)'\n```\n",
    )
    .unwrap();
    fs::write(vault.join("Plain.md"), "plain").unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    sync_vault(&relate, &Vault::open(&vault).unwrap().scan().unwrap().notes).unwrap();
    let rows = relate
        .query(
            "MATCH (n:Note) WHERE size(n.base_blocks) > 0 RETURN n.id AS id, n.base_blocks AS blocks",
            &monk_graph::Params::new(),
        )
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "Shelf");
    assert_eq!(
        rows[0]["blocks"],
        serde_json::json!(["filters: 'file.hasLink(this.file)'\n"])
    );
}

#[test]
fn days_and_tasks_meet_on_date_nodes() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir_all(vault.join("Daily")).unwrap();
    fs::write(
        vault.join("Daily/2026-12-07.md"),
        "# Monday\n- [ ] Call Sam 📅 2026-12-08\n",
    )
    .unwrap();
    fs::write(
        vault.join("Dune.md"),
        "---\nfinished: 2026-12-07\n---\nRead on [[2026-12-08]].\n- [x] Review ✅ 2026-12-07\n",
    )
    .unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let scan = || Vault::open(&vault).unwrap().scan().unwrap().notes;
    sync_vault(&relate, &scan()).unwrap();
    let on = |day: &str| -> Vec<String> {
        let mut out: Vec<String> = relate
            .query(
                "MATCH (d:Date {day: $day})<-[r]-(x)
                 RETURN coalesce(x.id, '') AS id, type(r) AS rel, coalesce(r.via, '') AS via",
                &monk_graph::params! { "day" => day },
            )
            .unwrap()
            .iter()
            .map(|r| {
                format!(
                    "{} {} {}",
                    r["rel"].as_str().unwrap(),
                    r["via"].as_str().unwrap(),
                    r["id"].as_str().unwrap()
                )
            })
            .collect();
        out.sort();
        out
    };
    assert_eq!(
        on("2026-12-07"),
        ["ON_DAY daily Daily/2026-12-07", "ON_DAY finished Dune"]
    );
    assert_eq!(
        on("2026-12-08"),
        ["DUE_ON  Daily/2026-12-07#1", "ON_DAY link Dune"]
    );
    let count = |q: &str| relate.query(q, &monk_graph::Params::new()).unwrap()[0]["n"].clone();
    assert_eq!(count("MATCH (t:Task) RETURN count(t) AS n"), 2);
    assert_eq!(
        count(
            "MATCH (:Note {id: 'Dune'})-[:HAS_TASK]->(t:Task {status: 'done'}) RETURN count(t) AS n"
        ),
        1
    );

    // Editing a note replaces its tasks; deleting it removes them and the
    // days only it was on.
    fs::write(vault.join("Daily/2026-12-07.md"), "# Monday\n").unwrap();
    fs::remove_file(vault.join("Dune.md")).unwrap();
    sync_vault(&relate, &scan()).unwrap();
    assert_eq!(count("MATCH (t:Task) RETURN count(t) AS n"), 0);
    assert_eq!(on("2026-12-08"), Vec::<String>::new());
    assert_eq!(count("MATCH (d:Date) RETURN count(d) AS n"), 1);
}

#[test]
fn blocks_and_attachments() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir_all(vault.join("img")).unwrap();
    fs::write(vault.join("img/cover.png"), "png").unwrap();
    fs::write(vault.join("spare.pdf"), "pdf").unwrap();
    fs::write(
        vault.join("Dune.md"),
        "A claim. ^claim\n\n> [!note]\n> ==Spice==",
    )
    .unwrap();
    fs::write(
        vault.join("Essay.md"),
        "[[Dune#^claim]] [[Dune#^gone]] ![[cover.png]] ![](missing.png) %%[[Hidden]]%%",
    )
    .unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let scan = || Vault::open(&vault).unwrap().scan().unwrap();
    assert_eq!(scan().files, ["img/cover.png", "spare.pdf"]);
    let r = sync_vault(&relate, &scan().notes).unwrap();
    assert_eq!((r.links, r.missing_links), (3, 1));
    let rows = |q: &str| -> Vec<String> {
        let mut out: Vec<String> = relate
            .query(q, &monk_graph::Params::new())
            .unwrap()
            .iter()
            .map(|r| r["x"].as_str().unwrap_or("").to_owned())
            .collect();
        out.sort();
        out
    };
    assert_eq!(
        rows(
            "MATCH (:Note {id: 'Essay'})-[e:LINKS_TO]->(t)
              RETURN coalesce(t.id, t.path, t.name) + ' ' + coalesce(e.block, '-') AS x"
        ),
        [
            "Dune claim",
            "Dune gone",
            "img/cover.png -",
            "missing.png -"
        ]
    );
    assert_eq!(
        rows("MATCH (:Note {id: 'Dune'})-[:HAS_BLOCK]->(b:Block) RETURN b.id + ' ' + b.text AS x"),
        ["Dune#^claim A claim."]
    );
    // A link to a block the note lacks.
    assert_eq!(
        rows(
            "MATCH (s:Note)-[e:LINKS_TO]->(n:Note) WHERE e.block IS NOT NULL
              AND NOT EXISTS { (n)-[:HAS_BLOCK]->(:Block {block_id: e.block}) }
              RETURN s.id + ' ' + e.block AS x"
        ),
        ["Essay gone"]
    );
    assert_eq!(
        queries::links(&relate, "Essay").unwrap().outgoing,
        [
            ("Dune#^claim".to_owned(), true),
            ("Dune#^gone".to_owned(), false),
            ("img/cover.png".to_owned(), true),
            ("missing.png".to_owned(), false),
        ]
    );
    assert_eq!(
        rows("MATCH (n:Note {id: 'Dune'}) RETURN n.callouts[0] + ' ' + n.highlights[0] AS x"),
        ["note Spice"]
    );

    // A new file turns a missing embed into a File; removing the embed
    // removes the File node.
    fs::write(vault.join("missing.png"), "png").unwrap();
    sync_vault(&relate, &scan().notes).unwrap();
    assert_eq!(
        rows("MATCH (f:File) RETURN f.path AS x"),
        ["img/cover.png", "missing.png"]
    );
    fs::write(vault.join("Essay.md"), "[[Dune#^claim]]").unwrap();
    sync_vault(&relate, &scan().notes).unwrap();
    assert_eq!(
        rows("MATCH (f:File) RETURN f.path AS x"),
        Vec::<String>::new()
    );
    assert_eq!(
        rows("MATCH (:Note)-[:HAS_BLOCK]->(b:Block) RETURN b.id AS x"),
        ["Dune#^claim"]
    );
}

#[test]
fn canvases_show_notes_files_and_edges() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("vault");
    fs::create_dir_all(v.join("img")).unwrap();
    fs::write(v.join("Dune.md"), "# Dune").unwrap();
    fs::write(v.join("Arrakis.md"), "# Arrakis").unwrap();
    fs::write(v.join("img/map.png"), "x").unwrap();
    fs::write(
        v.join("Board.canvas"),
        r#"{"nodes":[
            {"id":"d","type":"file","file":"Dune.md","x":0,"y":0,"width":1,"height":1},
            {"id":"a","type":"file","file":"Arrakis.md","x":0,"y":0,"width":1,"height":1},
            {"id":"m","type":"file","file":"img/map.png","x":0,"y":0,"width":1,"height":1},
            {"id":"t","type":"text","text":"About [[Dune]] and [[Fremen]]","x":0,"y":0,"width":1,"height":1}],
          "edges":[{"id":"e","fromNode":"d","toNode":"a","label":"set on"},
                   {"id":"f","fromNode":"t","toNode":"d"}]}"#,
    )
    .unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    let vault = Vault::open(&v).unwrap();
    let sync = || {
        let scan = vault.scan().unwrap();
        let (canvases, bad) = monk_vault::canvas::load_all(&vault, &scan.files, &scan.notes);
        assert!(bad.is_empty());
        monk_graph::sync_vault_with(&relate, &scan.notes, &canvases, false).unwrap()
    };
    let rows = |q: &str| -> Vec<String> {
        let mut out: Vec<String> = relate
            .query(q, &monk_graph::Params::new())
            .unwrap()
            .iter()
            .filter_map(|r| r.get("x")?.as_str().map(str::to_owned))
            .collect();
        out.sort();
        out
    };
    let contains = "MATCH (:Canvas {path: 'Board.canvas'})-[r:CONTAINS]->(x)
        RETURN r.node + ' ' + r.via + ' ' + coalesce(x.id, x.path, x.name) AS x";
    sync();
    assert_eq!(
        rows(contains),
        [
            "a file Arrakis",
            "d file Dune",
            "m file img/map.png",
            "t link Dune",
            "t link Fremen"
        ]
    );
    assert_eq!(
        rows("MATCH (a)-[e:CANVAS_EDGE]->(b) RETURN a.id + ' ' + e.label + ' ' + b.id AS x"),
        ["Dune set on Arrakis"]
    );
    // Nothing changed: nothing is written.
    let again = sync();
    assert_eq!((again.added, again.updated), (0, 0));
    assert_eq!(rows(contains).len(), 5);
    // A note the canvas shows goes away: the canvas points at what is missing.
    fs::remove_file(v.join("Arrakis.md")).unwrap();
    sync();
    assert_eq!(
        rows(contains),
        [
            "a file Arrakis",
            "d file Dune",
            "m file img/map.png",
            "t link Dune",
            "t link Fremen"
        ]
    );
    assert_eq!(
        rows("MATCH (:Canvas)-[:CONTAINS]->(m:Missing) RETURN m.name AS x"),
        ["Arrakis", "Fremen"]
    );
    assert_eq!(
        rows("MATCH (a)-[e:CANVAS_EDGE]->(b:Missing) RETURN a.id + ' ' + b.name AS x"),
        ["Dune Arrakis"]
    );
    // The canvas goes: so do its nodes and edges, and the file only it used.
    fs::remove_file(v.join("Board.canvas")).unwrap();
    sync();
    assert!(rows("MATCH (c:Canvas) RETURN c.path AS x").is_empty());
    assert!(rows("MATCH ()-[e:CANVAS_EDGE]->() RETURN e.id AS x").is_empty());
    assert!(rows("MATCH (f:File) RETURN f.path AS x").is_empty());
    assert!(rows("MATCH (m:Missing) RETURN m.name AS x").is_empty());
}
