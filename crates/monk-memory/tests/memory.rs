//! Promotion into the memory store against a real `relate` (skipped when
//! it is not on PATH) and, when `MONK_TEST_NEO4J_ENV` names a dotenv file
//! for a scratch Neo4j 2026.x, backup and restore through Neo4j itself.
//! Never point it at a database you care about: the test writes and then
//! deletes its own nodes.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use monk_core::ScopeConfig;
use monk_graph::{Relate, params};
use monk_memory::{MemoryStore, Neo4jEnv, QueryApi, backup, promote, recall, restore};
use monk_vault::Vault;
use serde_json::{Value, json};

fn relate_available() -> bool {
    let ok = std::process::Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("skipping: `relate` not on PATH (install from https://relatedb.ai)");
    }
    ok
}

fn vault(dir: &Path, person: &str, extra: &[(&str, &str)]) -> Vault {
    fs::create_dir_all(dir.join(".monk")).unwrap();
    fs::create_dir_all(dir.join("People")).unwrap();
    fs::create_dir_all(dir.join("Notes")).unwrap();
    fs::write(
        dir.join(format!("People/{person}.md")),
        "---\ntype: Person\n---\nA colleague.\n",
    )
    .unwrap();
    fs::write(
        dir.join("Notes/Meeting.md"),
        format!("---\ntags: [memory]\n---\nTalked with [[{person}]] about [[Plans]].\n"),
    )
    .unwrap();
    fs::write(
        dir.join("Notes/Plans.md"),
        "#memory\nThe plan. Secret body.\n",
    )
    .unwrap();
    for (path, text) in extra {
        fs::write(dir.join(path), text).unwrap();
    }
    Vault::open(dir).unwrap()
}

fn scope() -> ScopeConfig {
    ScopeConfig {
        tags: vec!["memory".into()],
        folders: vec!["People".into()],
        ..Default::default()
    }
}

/// Scan `v`, select the scope, promote under `name` at `now`.
fn promote_vault(store: &MemoryStore, v: &Vault, name: &str, now: &str) -> promote::Plan {
    let notes = v.scan().unwrap().notes;
    let sel = promote::select(&notes, &scope(), &BTreeSet::new());
    let staged = promote::stage(&notes, &sel, name, false, now);
    let ids: Vec<String> = notes.iter().map(|n| n.id.as_str().to_owned()).collect();
    promote::apply(store, &staged, name, &ids, now).unwrap()
}

fn rows(r: &Relate, cypher: &str, p: monk_graph::Params) -> Vec<Value> {
    recall::recall(r, cypher, &p, 100)
        .unwrap()
        .rows
        .into_iter()
        .map(Value::Object)
        .collect()
}

/// Phase 2's exit check on the local store: two vaults promote into one
/// memory store; a recall spans both, the shared person is one entity, a
/// deleted note is archived (not deleted) and comes back when restored,
/// promoting twice changes nothing, a newer stored copy wins, and recall
/// cannot write.
#[test]
fn two_vaults_meet_in_the_memory_store() {
    if !relate_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let relate = Path::new("relate");
    let path = tmp.path().join("memory/graph");
    let (va, vb) = ("work", "home");
    let a = vault(&tmp.path().join("a"), "Jane Doe", &[]);
    let b = vault(
        &tmp.path().join("b"),
        "Jane Doe",
        &[("Notes/Home.md", "#memory\nDinner with [[Plans]].\n")],
    );

    // A dry run before the store exists: everything is new.
    let notes = a.scan().unwrap().notes;
    let sel = promote::select(&notes, &scope(), &BTreeSet::new());
    assert_eq!(sel, ["Notes/Meeting", "Notes/Plans", "People/Jane Doe"]);
    let staged = promote::stage(&notes, &sel, va, false, "t0");
    assert!(MemoryStore::reader(relate, &path, 30).is_none());
    let dry = promote::plan(None, &staged, va, &[]).unwrap();
    assert_eq!(dry.new.len(), 3);

    let store = MemoryStore::open(relate, &path).unwrap();
    let first = promote_vault(&store, &a, va, "2026-12-08T01:00:00Z");
    assert_eq!((first.new.len(), first.updated.len()), (3, 0));
    promote_vault(&store, &b, vb, "2026-12-08T01:00:00Z");
    let ro = MemoryStore::reader(relate, &path, 30).unwrap();

    let spans = rows(
        &ro,
        "MATCH (n:Note)-[:MENTIONS]->(e:Entity {key: $k}) RETURN n.vault AS vault, n.source_id AS id, n.body AS body ORDER BY vault",
        params! { "k" => "person:jane doe" },
    );
    assert_eq!(
        spans,
        [
            json!({"vault": vb, "id": "Notes/Meeting", "body": null}),
            json!({"vault": va, "id": "Notes/Meeting", "body": null}),
        ]
    );
    let one = rows(
        &ro,
        "MATCH (e:Entity {key: $k}) RETURN count(e) AS n",
        params! { "k" => "person:jane doe" },
    );
    assert_eq!(one, [json!({"n": 1})]);
    let write = recall::recall(&ro, "CREATE (:Oops)", &params! {}, 10);
    assert!(write.is_err(), "recall must be read-only");

    // The same notes again: nothing new, nothing dropped, same graph.
    let again = promote_vault(&store, &a, va, "2026-12-08T01:00:00Z");
    assert_eq!(
        (again.new.len(), again.updated.len(), again.dropped),
        (0, 3, 0)
    );
    let status = monk_memory::status(&ro).unwrap();
    assert_eq!(
        status
            .iter()
            .map(|s| (s.vault.as_str(), s.notes))
            .collect::<Vec<_>>(),
        [(vb, 4), (va, 3)]
    );

    // Delete a note in vault a and drop a link; promote again.
    fs::remove_file(a.root().join("Notes/Plans.md")).unwrap();
    fs::write(
        a.root().join("Notes/Meeting.md"),
        "---\ntags: [memory]\n---\nNo links now.\n",
    )
    .unwrap();
    let out = promote_vault(&store, &a, va, "2026-12-08T02:00:00Z");
    assert_eq!(out.archive, ["Notes/Plans"]);
    assert!(
        out.dropped >= 2,
        "the stale MENTIONS and LINKS_TO go: {out:?}"
    );
    let ro = MemoryStore::reader(relate, &path, 30).unwrap();
    assert_eq!(
        rows(
            &ro,
            "MATCH (n:Note {vault: $v}) RETURN n.source_id AS id, n.archived_at AS archived ORDER BY id",
            params! { "v" => va },
        ),
        [
            json!({"id": "Notes/Meeting", "archived": null}),
            json!({"id": "Notes/Plans", "archived": "2026-12-08T02:00:00Z"}),
            json!({"id": "People/Jane Doe", "archived": null}),
        ]
    );
    assert_eq!(
        rows(
            &ro,
            "MATCH (n:Note {key: $k})-[r]->() RETURN type(r) AS t ORDER BY t",
            params! { "k" => "work:Notes/Meeting" },
        ),
        [json!({"t": "TAGGED"})]
    );

    // Restored, it is unarchived by the next promotion.
    fs::write(a.root().join("Notes/Plans.md"), "#memory\nBack.\n").unwrap();
    promote_vault(&store, &a, va, "2026-12-08T03:00:00Z");

    // A stored copy that is newer than the file wins.
    store
        .write(
            &["MATCH (n:Note {key: $k}) SET n.updated_at = '2999-01-01T00:00:00Z', n.title = 'kept'"],
            &params! { "k" => "work:Notes/Plans" },
        )
        .unwrap();
    let newer = promote_vault(&store, &a, va, "2026-12-08T04:00:00Z");
    assert_eq!(newer.kept_newer, ["work:Notes/Plans"]);
    let ro = MemoryStore::reader(relate, &path, 30).unwrap();
    assert_eq!(
        rows(
            &ro,
            "MATCH (n:Note {key: $k}) RETURN n.archived_at AS a, n.title AS title",
            params! { "k" => "work:Notes/Plans" },
        ),
        [json!({"a": null, "title": "kept"})]
    );

    // A snapshot is a store relate opens.
    let snap = restore::snapshot(relate, &path, &tmp.path().join("snapshots"), "s1").unwrap();
    assert_eq!(restore::counts(relate, &snap).unwrap().notes, 7);

    // A snapshot restores: into a new store, checked, then swapped in.
    let before = restore::counts(relate, &path).unwrap();
    store
        .write(
            &["MATCH (n:Note {key: $k}) SET n.title = 'changed after the snapshot'"],
            &params! { "k" => "work:Notes/Plans" },
        )
        .unwrap();
    drop(store);
    let pulled = tmp.path().join("restored");
    let got = restore::from_snapshot(relate, &snap, &pulled).unwrap();
    assert_eq!(got, before);
    assert!(
        restore::from_snapshot(relate, &snap, &pulled).is_err(),
        "dest exists"
    );
    let kept = restore::swap(&path, &pulled, "r0").unwrap().unwrap();
    assert!(kept.exists(), "the replaced store is kept");
    let ro = MemoryStore::reader(relate, &path, 30).unwrap();
    assert_eq!(
        rows(
            &ro,
            "MATCH (n:Note {key: $k}) RETURN n.title AS title",
            params! { "k" => "work:Notes/Plans" },
        ),
        [json!({"title": "kept"})]
    );
}

fn neo4j() -> Option<(Neo4jEnv, QueryApi)> {
    let file = std::env::var_os("MONK_TEST_NEO4J_ENV").map(PathBuf::from)?;
    let env = Neo4jEnv::load(&file).expect("MONK_TEST_NEO4J_ENV is readable");
    let api = QueryApi::new(&env, Duration::from_secs(30)).unwrap();
    Some((env, api))
}

/// The memory store backs up into Neo4j and restores from it: a stale
/// link is dropped there too, and a pull gives back the same notes.
#[test]
fn backup_and_restore_through_neo4j() {
    if !relate_available() {
        return;
    }
    let Some((env, api)) = neo4j() else {
        eprintln!("skipping: set MONK_TEST_NEO4J_ENV to a scratch Neo4j 2026.x env file");
        return;
    };
    let run = format!("t{}", std::process::id());
    let person = format!("Jane {run}");
    let name = format!("{run}-work");
    let tmp = tempfile::tempdir().unwrap();
    let relate = Path::new("relate");
    let path = tmp.path().join("memory/graph");
    let store = MemoryStore::open(relate, &path).unwrap();
    let a = vault(&tmp.path().join("a"), &person, &[]);
    promote_vault(&store, &a, &name, "2026-12-08T01:00:00Z");

    let dry = backup::backup(relate, &path, &env, &api, true).unwrap();
    assert_eq!(dry.dropped, 0);
    backup::backup(relate, &path, &env, &api, false).unwrap();
    let mentions = |api: &QueryApi| {
        recall::recall_remote(
            api,
            "MATCH (n:Note {vault: $v})-[:MENTIONS]->(e:Entity) RETURN count(e) AS n",
            &json!({ "v": name }),
            10,
        )
        .unwrap()
        .rows[0]["n"]
            .clone()
    };
    assert_eq!(mentions(&api), json!(1));

    // The link goes locally; a backup removes it from Neo4j as well.
    fs::write(
        a.root().join("Notes/Meeting.md"),
        "---\ntags: [memory]\n---\nNo links now.\n",
    )
    .unwrap();
    promote_vault(&store, &a, &name, "2026-12-08T02:00:00Z");
    let out = backup::backup(relate, &path, &env, &api, false).unwrap();
    assert!(out.dropped >= 1, "{out:?}");
    assert_eq!(mentions(&api), json!(0));

    let pulled = tmp.path().join("pulled");
    let counts = restore::pull(relate, &env, &pulled).unwrap();
    assert!(counts.notes >= 3, "{counts:?}");
    let kept = restore::swap(&path, &pulled, "r1").unwrap().unwrap();
    assert!(kept.exists() && path.exists());

    api.run(
        "MATCH (n:Note {vault: $v}) DETACH DELETE n",
        &json!({ "v": name }),
        false,
    )
    .unwrap();
    api.run(
        "MATCH (e:Entity {key: $k}) DETACH DELETE e",
        &json!({ "k": format!("person:{}", person.to_lowercase()) }),
        false,
    )
    .unwrap();
    // Its tag too, unless something else in the database still uses it.
    api.run(
        "MATCH (t:Tag {name: $t}) WHERE NOT (t)--() DELETE t",
        &json!({ "t": "memory" }),
        false,
    )
    .unwrap();
    assert_eq!(
        recall::recall_remote(
            &api,
            "MATCH (t:Tag {name: 'memory'}) WHERE NOT (t)--() RETURN count(t) AS n",
            &json!({}),
            10,
        )
        .unwrap()
        .rows[0]["n"],
        json!(0),
        "the test leaves no orphan tag"
    );
}
