//! The app core against a temporary vault. The graph is optional: these
//! tests pass with or without `relate` on PATH.

use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use monk_app::App;
use monk_vault::Saved;
use serde_json::{Map, json};

fn vault() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".monk")).unwrap();
    // Keep these tests off any real `relate` store.
    fs::write(
        root.join(".monk/config.toml"),
        "[graph]\nrelate_bin = \"/nonexistent/relate\"\n[app]\ncapture = \"note\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("Books")).unwrap();
    fs::create_dir_all(root.join("Templates")).unwrap();
    fs::write(
        root.join("Books/Dune.md"),
        "---\nstatus: todo\n---\n# Dune\nSee [[Arrakis]].",
    )
    .unwrap();
    fs::write(root.join("Arrakis.md"), "Desert planet in [[Dune]].").unwrap();
    fs::write(
        root.join("Templates/Book.md"),
        "---\nstatus: todo\n---\n# {{title}}\n",
    )
    .unwrap();
    fs::write(
        root.join("Reading.base"),
        "filters: file.inFolder(\"Books\")\nviews:\n  - type: kanban\n    name: Board\n    groupBy:\n      property: status\n      direction: ASC\n",
    )
    .unwrap();
    let app = App::open(root).unwrap();
    (dir, app)
}

#[test]
fn reads_links_and_searches() {
    let (_dir, app) = vault();
    assert!(!app.has_graph());
    let files: Vec<_> = app.files().unwrap().into_iter().map(|f| f.path).collect();
    assert!(files.contains(&"Reading.base".to_owned()));
    assert!(files.contains(&"Books".to_owned()));
    assert!(!files.iter().any(|f| f.starts_with(".monk")));

    assert_eq!(app.resolve("dune").as_deref(), Some("Books/Dune.md"));
    let back = app.backlinks("Books/Dune.md");
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].path, "Arrakis.md");
    assert_eq!(back[0].line, "Desert planet in [[Dune]].");

    let hits = app.search("desert planet", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "Arrakis.md");
    assert!(
        app.search("dune", 10)[0].path == "Books/Dune.md",
        "title matches first"
    );
}

#[test]
fn editing_a_cell_writes_the_property_and_the_view_sees_it() {
    let (dir, app) = vault();
    let board = app.base("Reading.base", Some("Board")).unwrap();
    assert_eq!(board.rows.len(), 1);
    assert_eq!(board.rows[0].values["note.status"], json!("todo"));

    let saved = app
        .set_property("Books/Dune.md", "note.status", &json!("done"))
        .unwrap();
    assert!(matches!(saved, Saved::Written { .. }));
    assert_eq!(
        fs::read_to_string(dir.path().join("Books/Dune.md")).unwrap(),
        "---\nstatus: done\n---\n# Dune\nSee [[Arrakis]]."
    );
    let board = app.base("Reading.base", None).unwrap();
    assert_eq!(board.rows[0].values["note.status"], json!("done"));
    assert!(
        app.set_property("Books/Dune.md", "file.name", &json!("x"))
            .is_err()
    );
}

#[test]
fn saves_are_hash_checked() {
    let (dir, app) = vault();
    let doc = app.read("Arrakis.md").unwrap();
    let Saved::Written { hash } = app.save("Arrakis.md", Some(&doc.hash), "v2").unwrap() else {
        panic!()
    };
    fs::write(dir.path().join("Arrakis.md"), "changed outside").unwrap();
    assert!(matches!(
        app.save("Arrakis.md", Some(&hash), "v3").unwrap(),
        Saved::Conflict { .. }
    ));
    assert_eq!(
        fs::read_to_string(dir.path().join("Arrakis.md")).unwrap(),
        "changed outside"
    );
}

#[test]
fn creates_from_templates_and_captures() {
    let (dir, app) = vault();
    let mut props = Map::new();
    props.insert("status".into(), json!("reading"));
    let doc = app
        .create_note("Books", "Emma", Some("Templates/Book.md"), &props)
        .unwrap();
    assert_eq!(doc.path, "Books/Emma.md");
    assert_eq!(doc.text, "---\nstatus: reading\n---\n# Emma\n");
    assert_eq!(app.templates(), ["Templates/Book.md"]);
    assert_eq!(app.base("Reading.base", None).unwrap().rows.len(), 2);

    let c = app.capture("Call Sam about the trip\nmore detail").unwrap();
    assert!(c.created);
    assert_eq!(c.path, "Inbox/Call Sam about the trip.md");
    let text = fs::read_to_string(dir.path().join(&c.path)).unwrap();
    assert!(
        text.ends_with("Call Sam about the trip\nmore detail\n"),
        "{text}"
    );
    assert!(app.capture("   ").is_err());

    fs::write(
        dir.path().join("Templates/Daily.md"),
        "# {{date:dddd D MMMM}}\n",
    )
    .unwrap();
    let daily = app.daily(Some("2026-12-07")).unwrap();
    assert_eq!(daily.text, "# Monday 7 December\n", "the note's own date");
    assert_eq!(daily.path, "Daily/2026-12-07.md");
    assert_eq!(
        app.daily(Some("2026-12-07")).unwrap().hash,
        daily.hash,
        "opened, not re-created"
    );
}

#[test]
fn daily_capture_appends() {
    let (dir, _) = vault();
    fs::write(
        dir.path().join(".monk/config.toml"),
        "[graph]\nrelate_bin = \"/nonexistent/relate\"\n[app]\ncapture = \"daily\"\n",
    )
    .unwrap();
    let app = App::open(dir.path()).unwrap();
    let a = app.capture("first").unwrap();
    let b = app.capture("second").unwrap();
    assert_eq!(a.path, b.path);
    assert!(!a.created);
    let text = fs::read_to_string(dir.path().join(&a.path)).unwrap();
    let lines: Vec<_> = text.lines().filter(|l| l.starts_with("- ")).collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with(" first") && lines[1].ends_with(" second"));
}

#[test]
fn the_watcher_reports_outside_edits() {
    let (dir, app) = vault();
    let app = Arc::new(app);
    let (tx, rx) = std::sync::mpsc::channel();
    app.watch(move |c| tx.send(c).unwrap()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    fs::write(dir.path().join("Arrakis.md"), "Edited elsewhere").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let changes = loop {
        let c = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a change event");
        if c.paths.contains(&"Arrakis.md".to_owned()) || Instant::now() > deadline {
            break c;
        }
    };
    assert!(changes.paths.contains(&"Arrakis.md".to_owned()));
    assert_eq!(app.search("elsewhere", 5).len(), 1, "the scan is fresh");
}
