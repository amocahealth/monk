//! Promotion against a real `relate` (skipped when it is not on PATH) and,
//! when `MONK_TEST_NEO4J_ENV` names a dotenv file for a scratch Neo4j
//! 2026.x, against Neo4j itself. Never point it at a database you care
//! about: the test writes and then deletes its own nodes.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use monk_core::ScopeConfig;
use monk_graph::{Relate, params};
use monk_memory::{Neo4jEnv, QueryApi, promote, recall};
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

#[test]
fn staging_store_has_the_memory_shape() {
    if !relate_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(&tmp.path().join("v"), "Jane Doe", &[]);
    let notes = v.scan().unwrap().notes;
    let selected = promote::select(&notes, &scope(), &BTreeSet::new());
    assert_eq!(
        selected,
        ["Notes/Meeting", "Notes/Plans", "People/Jane Doe"]
    );
    let staged = promote::stage(&notes, &selected, "work", false, "2026-12-08T00:00:00Z");
    let db = tmp.path().join("staging");
    promote::write_staging(Path::new("relate"), &db, &staged).unwrap();
    let r = Relate::new("relate", &db).read_only();
    let rows = r
        .query(
            "MATCH (n:Note {key: $k})-[:MENTIONS]->(e:Entity) RETURN n.vault AS vault, n.source_id AS id, n.body AS body, e.key AS entity",
            &params! { "k" => "work:Notes/Meeting" },
        )
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["vault"], "work");
    assert_eq!(rows[0]["id"], "Notes/Meeting");
    assert_eq!(rows[0]["body"], Value::Null);
    assert_eq!(rows[0]["entity"], "person:jane doe");
    let counts = r
        .query(
            "MATCH ()-[l:LINKS_TO]->() WITH count(l) AS links MATCH (:Note)-[t:TAGGED]->(:Tag) RETURN links, count(t) AS tagged",
            &params! {},
        )
        .unwrap();
    assert_eq!(counts[0]["links"], 2);
    assert_eq!(counts[0]["tagged"], 2);
}

fn neo4j() -> Option<(Neo4jEnv, QueryApi)> {
    let file = std::env::var_os("MONK_TEST_NEO4J_ENV").map(PathBuf::from)?;
    let env = Neo4jEnv::load(&file).expect("MONK_TEST_NEO4J_ENV is readable");
    let api = QueryApi::new(&env, Duration::from_secs(30)).unwrap();
    Some((env, api))
}

/// Two vaults promote into one Neo4j; a recall spans both, the shared
/// person is one entity, a deleted note is archived, not deleted.
#[test]
fn two_vaults_meet_in_long_term_memory() {
    if !relate_available() {
        return;
    }
    let Some((env, api)) = neo4j() else {
        eprintln!("skipping: set MONK_TEST_NEO4J_ENV to a scratch Neo4j 2026.x env file");
        return;
    };
    let run = format!("t{}", std::process::id());
    let person = format!("Jane {run}");
    let (va, vb) = (format!("{run}-work"), format!("{run}-home"));
    let tmp = tempfile::tempdir().unwrap();
    let relate = Path::new("relate");
    let promote_vault = |v: &Vault, name: &str, now: &str| {
        let notes = v.scan().unwrap().notes;
        let sel = promote::select(&notes, &scope(), &BTreeSet::new());
        let staged = promote::stage(&notes, &sel, name, false, now);
        let ids: Vec<String> = notes.iter().map(|n| n.id.as_str().to_owned()).collect();
        promote::execute(
            relate,
            v.root(),
            &env,
            &api,
            name,
            &staged,
            &ids,
            now,
            false,
        )
        .unwrap()
    };
    let a = vault(&tmp.path().join("a"), &person, &[]);
    let b = vault(
        &tmp.path().join("b"),
        &person,
        &[("Notes/Home.md", "#memory\nDinner with [[Plans]].\n")],
    );
    let dry = {
        let notes = a.scan().unwrap().notes;
        let sel = promote::select(&notes, &scope(), &BTreeSet::new());
        let staged = promote::stage(&notes, &sel, &va, false, "t0");
        promote::execute(relate, a.root(), &env, &api, &va, &staged, &[], "t0", true).unwrap()
    };
    assert_eq!((dry.dropped, dry.archived), (0, 0));
    promote_vault(&a, &va, "2026-12-08T01:00:00Z");
    promote_vault(&b, &vb, "2026-12-08T01:00:00Z");

    let spans = recall::recall(
        &api,
        "MATCH (n:Note)-[:MENTIONS]->(e:Entity {key: $k}) RETURN n.vault AS vault, n.source_id AS id ORDER BY vault",
        &json!({ "k": format!("person:{}", person.to_lowercase()) }),
        10,
    )
    .unwrap();
    assert_eq!(
        spans.rows.values,
        [
            vec![json!(vb), json!("Notes/Meeting")],
            vec![json!(va), json!("Notes/Meeting")]
        ]
    );
    let entities = recall::recall(
        &api,
        "MATCH (e:Entity {key: $k}) RETURN count(e) AS n",
        &json!({ "k": format!("person:{}", person.to_lowercase()) }),
        10,
    )
    .unwrap();
    assert_eq!(entities.rows.values[0][0], json!(1));
    let write = recall::recall(&api, "CREATE (:Oops)", &json!({}), 10);
    assert!(write.is_err(), "recall must be read-only");

    // Delete a note in vault a and drop a link; promote again.
    fs::remove_file(a.root().join("Notes/Plans.md")).unwrap();
    fs::write(
        a.root().join("Notes/Meeting.md"),
        "---\ntags: [memory]\n---\nNo links now.\n",
    )
    .unwrap();
    let out = promote_vault(&a, &va, "2026-12-08T02:00:00Z");
    assert_eq!(out.archived, 1);
    assert!(out.dropped >= 1, "the stale MENTIONS goes: {out:?}");
    let rows = recall::recall(
        &api,
        "MATCH (n:Note {vault: $v}) RETURN n.source_id AS id, n.archived_at AS archived ORDER BY id",
        &json!({ "v": va }),
        10,
    )
    .unwrap();
    assert_eq!(
        rows.rows.values,
        [
            vec![json!("Notes/Meeting"), Value::Null],
            vec![json!("Notes/Plans"), json!("2026-12-08T02:00:00Z")],
            vec![json!(format!("People/{person}")), Value::Null],
        ]
    );
    // Restored, it is unarchived by the next promotion.
    fs::write(a.root().join("Notes/Plans.md"), "#memory\nBack.\n").unwrap();
    promote_vault(&a, &va, "2026-12-08T03:00:00Z");
    let back = recall::recall(
        &api,
        "MATCH (n:Note {key: $k}) RETURN n.archived_at AS a",
        &json!({ "k": format!("{va}:Notes/Plans") }),
        10,
    )
    .unwrap();
    assert_eq!(back.rows.values[0][0], Value::Null);

    api.run(
        "MATCH (n:Note) WHERE n.vault IN $v DETACH DELETE n",
        &json!({ "v": [va, vb] }),
        false,
    )
    .unwrap();
    api.run(
        "MATCH (e:Entity {key: $k}) DETACH DELETE e",
        &json!({ "k": format!("person:{}", person.to_lowercase()) }),
        false,
    )
    .unwrap();
}
