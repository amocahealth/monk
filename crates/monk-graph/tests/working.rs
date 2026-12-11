//! Agent working memory against a real `relate` (skipped without it):
//! it survives `monk index`, a rename, and a deleted store (replayed from
//! the log).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::process::Command;

use monk_graph::working::{self, EntityRow, MemoryRecord, ObservationRow, SessionRow};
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
fn working_memory_survives_index_rename_and_rebuild() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(root.join("Dune.md"), "# Dune\nBy Frank Herbert.\n").unwrap();
    let vault = Vault::open(&root).unwrap();
    let db = root.join(".monk/graph");
    let relate = Relate::new("relate", &db);
    index_vault(&vault, &relate, 0).unwrap();

    let session = SessionRow {
        id: "s1".into(),
        title: "Who wrote Dune?".into(),
        model: "claude-opus-5-5".into(),
        started_at: "2026-12-08T00:00:00Z".into(),
    };
    working::append_line(&working::sessions_dir(&root).join("s1.jsonl"), &session).unwrap();
    working::write_session(&relate, &session).unwrap();
    let frank = EntityRow::new("person", "Frank Herbert");
    let record = MemoryRecord {
        at: "2026-12-08T00:01:00Z".into(),
        session: Some("s1".into()),
        mentions: vec![("Dune".into(), frank.key.clone())],
        observations: vec![ObservationRow {
            id: "o1".into(),
            text: "Frank Herbert wrote Dune.".into(),
            about: vec![frank.key.clone()],
            note_ids: vec!["Dune".into()],
        }],
        entities: vec![frank],
    };
    working::remember(&relate, &root, &record).unwrap();
    let full = "MATCH (s:Session)<-[:FROM]-(o:Observation)-[:FROM]->(n:Note)-[:MENTIONS]->(e:Entity)<-[:ABOUT]-(o) RETURN count(*) AS n";
    assert_eq!(count(&relate, full), 1);

    // Indexing again, and renaming the note, keep it attached.
    index_vault(&vault, &relate, 0).unwrap();
    fs::rename(root.join("Dune.md"), root.join("Dune (novel).md")).unwrap();
    index_vault(&vault, &relate, 0).unwrap();
    assert_eq!(count(&relate, full), 1);
    let ids = relate
        .query(
            "MATCH (o:Observation)-[:FROM]->(n:Note) RETURN n.id AS id, o.note_ids AS old",
            &params! {},
        )
        .unwrap();
    assert_eq!(ids[0]["id"], "Dune (novel)");
    assert_eq!(ids[0]["old"], serde_json::json!(["Dune"]));

    // A deleted store is rebuilt from the vault plus the logs.
    fs::remove_dir_all(&db).unwrap();
    // An agent session that starts before the first index must not hide
    // what the logs hold.
    monk_graph::schema::ensure(&relate).unwrap();
    working::write_session(
        &relate,
        &SessionRow {
            id: "s2".into(),
            ..session.clone()
        },
    )
    .unwrap();
    let out = index_vault(&vault, &relate, 0).unwrap();
    assert_eq!((out.restored.sessions, out.restored.records), (1, 1));
    assert_eq!(
        count(
            &relate,
            "MATCH (o:Observation)-[:ABOUT]->(e:Entity) RETURN count(*) AS n"
        ),
        1
    );
    assert_eq!(count(&relate, "MATCH (s:Session) RETURN count(s) AS n"), 2);
    // The renamed note is not the one the log names, so only its id is kept.
    assert_eq!(
        count(
            &relate,
            "MATCH (:Observation)-[:FROM]->(:Note) RETURN count(*) AS n"
        ),
        0
    );
    // A second index does not replay again.
    let again = index_vault(&vault, &relate, 0).unwrap();
    assert_eq!(again.restored.records, 0);
}
