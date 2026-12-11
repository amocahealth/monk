//! A long-lived `relate serve` behind `Relate`: writes go through it while
//! it runs, read-only handles keep using the process, and a file left by a
//! dead server never stops a write. Skipped when `relate` is not installed.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use monk_graph::serve::{Server, discover, discovery_path, serve_unless_served};
use monk_graph::{GraphError, Relate, params};

fn relate_available() -> bool {
    // These tests start their own servers; under the dev switch every
    // store is already served.
    if std::env::var_os("MONK_RELATE_SERVE").is_some_and(|v| !v.is_empty() && v != "0") {
        eprintln!("skipping: MONK_RELATE_SERVE serves every store already");
        return false;
    }
    let ok = Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("skipping: `relate` not on PATH (install from https://relatedb.ai)");
    }
    ok
}

fn count(relate: &Relate) -> i64 {
    relate
        .query("MATCH (n:Thing) RETURN count(n) AS n", &params! {})
        .unwrap()[0]["n"]
        .as_i64()
        .unwrap()
}

#[test]
fn writes_go_through_the_server_and_survive_it() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join(".monk/graph");
    let bin = Path::new("relate");
    let relate = Relate::new(bin, &db);
    relate
        .query("CREATE (:Thing {name: $n})", &params! {"n" => "before"})
        .unwrap();

    let server = Server::start(bin, &db).unwrap();
    let file = discovery_path(&db);
    assert_eq!(file, dir.path().join(".monk/graph.serve.json"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the file holds the password");
    }
    assert_eq!(discover(&db).as_ref(), Some(server.discovery()));
    // A second long-running process finds it and does not start another.
    assert!(serve_unless_served(bin, &db).is_none());

    // Writes and transactions reach the served store...
    relate
        .query("CREATE (:Thing {name: $n})", &params! {"n" => "served"})
        .unwrap();
    relate
        .transaction(
            &[
                "CREATE (:Thing {name: $a})",
                "MATCH (t:Thing {name: $a}) SET t.seen = true",
            ],
            &params! {"a" => "tx"},
        )
        .unwrap();
    // ...a failed transaction leaves nothing behind...
    let err = relate.transaction(
        &["CREATE (:Thing {name: $a})", "THIS IS NOT CYPHER"],
        &params! {"a" => "rolled back"},
    );
    assert!(matches!(err, Err(GraphError::Query { .. })), "{err:?}");
    // ...and read-only handles see them through their own process.
    assert_eq!(count(&relate.clone().read_only()), 3);
    assert_eq!(count(&relate), 3);

    // A file whose password the server refuses is ignored: the write falls
    // back to the process, which finds the store held.
    let mut stale = serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap();
    let real = stale.clone();
    stale["password"] = "wrong".into();
    fs::write(&file, stale.to_string()).unwrap();
    let held = relate.query("CREATE (:Thing)", &params! {});
    assert!(
        matches!(&held, Err(GraphError::Query { code, .. }) if code == "conflict"),
        "{held:?}"
    );
    fs::write(&file, real.to_string()).unwrap();

    // Stopping the server removes its file and lets go of the store.
    server.stop();
    assert!(!file.exists());
    relate
        .query("CREATE (:Thing {name: $n})", &params! {"n" => "after"})
        .unwrap();
    assert_eq!(count(&relate), 4);

    // A file left by a killed server points nowhere: writes still work.
    fs::write(&file, real.to_string()).unwrap();
    relate.query("CREATE (:Thing)", &params! {}).unwrap();
    assert_eq!(count(&relate), 5);
}

#[test]
fn a_deleted_store_is_not_served() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("graph");
    let server = Server::start(Path::new("relate"), &db).unwrap();
    assert!(discover(&db).is_some());
    fs::remove_dir_all(&db).unwrap();
    assert!(
        discover(&db).is_none(),
        "writes would vanish with the old files"
    );
    drop(server);
}
