//! Rename detection against a real `relate` binary (skipped when it is not
//! installed).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use monk_graph::{Params, Relate, SyncReport, queries, sync_vault};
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

fn sync(relate: &Relate, vault: &Path) -> SyncReport {
    sync_vault(relate, &Vault::open(vault).unwrap().scan().unwrap().notes).unwrap()
}

fn setup() -> (tempfile::TempDir, std::path::PathBuf, Relate) {
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("vault");
    fs::create_dir_all(v.join("Projects")).unwrap();
    fs::write(v.join("Projects/Monk.md"), "# Monk\nthe project").unwrap();
    fs::write(v.join("Index.md"), "[[Projects/Monk]] and [[Monk]]").unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    sync(&relate, &v);
    (dir, v, relate)
}

#[test]
fn a_moved_note_keeps_its_node_and_attached_data() {
    if !relate_available() {
        return;
    }
    let (_dir, v, relate) = setup();
    // Data the vault does not own, like future agent memory, hangs off the node.
    relate
        .query(
            "MATCH (n:Note {id: 'Projects/Monk'}) CREATE (:Observation {text: 'kept'})-[:ABOUT]->(n)",
            &Params::new(),
        )
        .unwrap();

    fs::create_dir_all(v.join("Archive")).unwrap();
    fs::rename(v.join("Projects/Monk.md"), v.join("Archive/Monk.md")).unwrap();
    let r = sync(&relate, &v);
    assert_eq!(
        r.renamed,
        [("Projects/Monk".to_owned(), "Archive/Monk".to_owned())]
    );
    assert_eq!((r.added, r.removed, r.unchanged), (0, 0, 1));

    let rows = relate
        .query(
            "MATCH (o:Observation)-[:ABOUT]->(n:Note)
             RETURN n.id AS id, n.path AS path, n.former_ids AS former",
            &Params::new(),
        )
        .unwrap();
    assert_eq!(
        rows.len(),
        1,
        "the attached observation survived the rename"
    );
    assert_eq!(rows[0]["id"], "Archive/Monk");
    assert_eq!(rows[0]["path"], "Archive/Monk.md");
    assert_eq!(rows[0]["former"], serde_json::json!(["Projects/Monk"]));

    // `[[Monk]]` still resolves by file name; `[[Projects/Monk]]` is now missing.
    let links = queries::links(&relate, "Index").unwrap();
    assert_eq!(
        links.outgoing,
        [
            ("Archive/Monk".to_owned(), true),
            ("Projects/Monk".to_owned(), false)
        ]
    );

    // The old name still finds the note; former names are listed.
    assert_eq!(
        queries::find_note(&relate, "Projects/Monk")
            .unwrap()
            .as_deref(),
        Some("Archive/Monk")
    );
    assert_eq!(
        queries::former_names(&relate).unwrap(),
        [("Projects/Monk".to_owned(), "Archive/Monk".to_owned())]
    );
}

#[test]
fn renaming_back_and_forth_keeps_a_clean_history() {
    if !relate_available() {
        return;
    }
    let (_dir, v, relate) = setup();
    fs::rename(v.join("Projects/Monk.md"), v.join("Projects/Monk 2.md")).unwrap();
    sync(&relate, &v);
    fs::rename(v.join("Projects/Monk 2.md"), v.join("Projects/Monk.md")).unwrap();
    let r = sync(&relate, &v);
    assert_eq!(
        r.renamed,
        [("Projects/Monk 2".to_owned(), "Projects/Monk".to_owned())]
    );
    let rows = relate
        .query(
            "MATCH (n:Note {id: 'Projects/Monk'}) RETURN n.former_ids AS former",
            &Params::new(),
        )
        .unwrap();
    assert_eq!(
        rows[0]["former"],
        serde_json::json!(["Projects/Monk 2"]),
        "the current id is never listed as a former one"
    );
}

#[test]
fn identical_files_are_not_guessed_at() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("vault");
    fs::create_dir_all(&v).unwrap();
    fs::write(v.join("A.md"), "same").unwrap();
    let relate = Relate::new("relate", dir.path().join("graph"));
    sync(&relate, &v);

    // One file vanishes, two identical ones appear: which is the rename?
    fs::remove_file(v.join("A.md")).unwrap();
    fs::write(v.join("B.md"), "same").unwrap();
    fs::write(v.join("C.md"), "same").unwrap();
    let r = sync(&relate, &v);
    assert!(r.renamed.is_empty());
    assert_eq!((r.added, r.removed), (2, 1));

    // Moved and rewritten until little is left of it: an add and a remove.
    fs::rename(v.join("B.md"), v.join("D.md")).unwrap();
    fs::write(v.join("D.md"), "same, but edited").unwrap();
    let r = sync(&relate, &v);
    assert!(r.renamed.is_empty());
    assert_eq!((r.added, r.removed), (1, 1));
}

const LONG: &str = "Monk is a local-first second brain. The vault is the source of truth, \
    and the harness graph is rebuilt from it. Notes link to notes, and tags group them.";

#[test]
fn a_note_edited_and_moved_in_one_step_is_a_rename() {
    if !relate_available() {
        return;
    }
    let (_dir, v, relate) = setup();
    fs::write(v.join("Projects/Monk.md"), LONG).unwrap();
    sync(&relate, &v);

    // Moved to another folder, same file name, one sentence added.
    fs::create_dir_all(v.join("Archive")).unwrap();
    fs::remove_file(v.join("Projects/Monk.md")).unwrap();
    fs::write(
        v.join("Archive/Monk.md"),
        format!("{LONG} Edited on the way."),
    )
    .unwrap();
    let r = sync(&relate, &v);
    assert_eq!(
        r.renamed,
        [("Projects/Monk".to_owned(), "Archive/Monk".to_owned())]
    );
    assert_eq!(r.edited_renames, ["Archive/Monk"]);
    assert_eq!((r.added, r.removed), (0, 0));
    assert_eq!(
        queries::find_note(&relate, "Projects/Monk")
            .unwrap()
            .as_deref(),
        Some("Archive/Monk")
    );
    let body = relate
        .query(
            "MATCH (n:Note {id: 'Archive/Monk'}) RETURN n.body AS b",
            &Params::new(),
        )
        .unwrap();
    assert!(
        body[0]["b"]
            .as_str()
            .unwrap()
            .ends_with("Edited on the way.")
    );

    // Renamed in its folder and edited: still a rename.
    fs::remove_file(v.join("Archive/Monk.md")).unwrap();
    fs::write(
        v.join("Archive/Monk notes.md"),
        format!("{LONG} Edited twice."),
    )
    .unwrap();
    let r = sync(&relate, &v);
    assert_eq!(
        r.renamed,
        [("Archive/Monk".to_owned(), "Archive/Monk notes".to_owned())]
    );

    // New folder and new name and edited: too much to guess.
    fs::remove_file(v.join("Archive/Monk notes.md")).unwrap();
    fs::write(
        v.join("Projects/Other.md"),
        format!("{LONG} Edited thrice."),
    )
    .unwrap();
    let r = sync(&relate, &v);
    assert!(r.renamed.is_empty());
    assert_eq!((r.added, r.removed), (1, 1));
}

#[test]
fn two_equally_similar_candidates_are_not_guessed_at() {
    if !relate_available() {
        return;
    }
    let (_dir, v, relate) = setup();
    fs::write(v.join("Projects/Monk.md"), LONG).unwrap();
    sync(&relate, &v);
    fs::remove_file(v.join("Projects/Monk.md")).unwrap();
    fs::create_dir_all(v.join("A")).unwrap();
    fs::create_dir_all(v.join("B")).unwrap();
    fs::write(v.join("A/Monk.md"), format!("{LONG} Same edit.")).unwrap();
    fs::write(v.join("B/Monk.md"), format!("{LONG} Same edit.")).unwrap();
    let r = sync(&relate, &v);
    assert!(r.renamed.is_empty());
    assert_eq!((r.added, r.removed), (2, 1));
}

#[test]
fn template_notes_and_short_notes_are_not_renames() {
    if !relate_available() {
        return;
    }
    let (_dir, v, relate) = setup();
    // Daily notes from one template: the headings are shared, the day's
    // lines are not.
    let daily = |date: &str, lines: &str| {
        format!(
            "---\ndate: {date}\n---\n# {date}\n\n## Tasks\n- [ ] review the inbox and plan the day ahead\n\n## Notes\n{lines}\n\n## Log\nWhat went well today, and what to change tomorrow morning.\n"
        )
    };
    fs::create_dir_all(v.join("Daily")).unwrap();
    fs::write(
        v.join("Daily/2026-12-06.md"),
        daily("2026-12-06", "Met Ana about the garden."),
    )
    .unwrap();
    fs::write(
        v.join("Daily/2026-12-07.md"),
        daily("2026-12-07", "Fixed the bike."),
    )
    .unwrap();
    fs::write(v.join("Hello world.md"), "hello world").unwrap();
    sync(&relate, &v);
    fs::remove_file(v.join("Daily/2026-12-07.md")).unwrap();
    fs::write(
        v.join("Daily/2026-12-08.md"),
        daily("2026-12-08", "Read in the park."),
    )
    .unwrap();
    fs::remove_file(v.join("Hello world.md")).unwrap();
    fs::write(v.join("Hello there.md"), "hello there").unwrap();
    let r = sync(&relate, &v);
    assert!(r.renamed.is_empty(), "{:?}", r.renamed);
    assert_eq!((r.added, r.removed), (2, 2));
}

/// `monk mv`'s order: move, sync (a rename, so the node is kept), fix the
/// links, sync again. No link is left pointing at a missing note.
#[test]
fn a_planned_move_keeps_the_node_and_every_link() {
    if !relate_available() {
        return;
    }
    let (_dir, v, relate) = setup();
    let vault = Vault::open(&v).unwrap();
    let notes = vault.scan().unwrap().notes;
    let plan = vault
        .plan_move(&notes, &"Projects/Monk".into(), "Archive/Monk 2026.md")
        .unwrap();
    assert_eq!(
        vault.apply_op(&plan.ops[0]).unwrap(),
        monk_vault::Applied::Written
    );
    let r = sync(&relate, &v);
    assert_eq!(
        r.renamed,
        [("Projects/Monk".to_owned(), "Archive/Monk 2026".to_owned())]
    );
    for patch in &plan.patches {
        assert_eq!(
            vault.apply_patch(patch).unwrap(),
            monk_vault::Applied::Written
        );
    }
    let r = sync(&relate, &v);
    assert_eq!(r.missing_links, 0);
    assert_eq!(
        fs::read_to_string(v.join("Index.md")).unwrap(),
        "[[Monk 2026]] and [[Monk 2026]]"
    );
    let links = queries::links(&relate, "Index").unwrap();
    assert_eq!(links.outgoing, [("Archive/Monk 2026".to_owned(), true)]);
}
