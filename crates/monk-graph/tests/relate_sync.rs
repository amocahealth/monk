//! End-to-end tests against a real `relate` binary. Skipped (with a note)
//! when `relate` is not on PATH, so `cargo test` works on a fresh machine.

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
