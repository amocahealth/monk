//! The app core against a temporary vault. The graph is optional: these
//! tests pass with or without `relate` on PATH.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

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

#[test]
fn creates_a_note_from_a_type() {
    let (dir, app) = vault();
    let root = dir.path();
    fs::create_dir_all(root.join(".monk/types")).unwrap();
    fs::write(
        root.join(".monk/types/Book.toml"),
        "folder = \"Books\"\ntemplate = \"Templates/Book.md\"\n[properties]\nauthor = { type = \"link\", required = true }\ngenres = \"multitext\"\nstatus = \"text\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join(".obsidian")).unwrap();
    fs::write(
        root.join(".obsidian/types.json"),
        "{\n  \"types\": {\n    \"status\": \"text\"\n  }\n}",
    )
    .unwrap();

    let plan = app
        .plan_typed_note("book", "The Dispossessed", &Default::default())
        .unwrap();
    assert_eq!(plan.type_name, "Book");
    assert_eq!(plan.path, "Books/The Dispossessed.md");
    assert_eq!(
        plan.text,
        "---\nstatus: todo\ntype: Book\nauthor:\ngenres: []\n---\n# The Dispossessed\n"
    );
    let (_, new) = plan.types_json.clone().unwrap();
    assert!(new.contains("\"author\": \"text\"") && new.contains("\"genres\": \"multitext\""));
    // Planning writes nothing.
    assert!(!root.join("Books/The Dispossessed.md").exists());

    let doc = app.create_typed_note(&plan).unwrap();
    assert_eq!(doc.text, plan.text);
    let note = monk_vault::Vault::open(root)
        .unwrap()
        .scan()
        .unwrap()
        .notes
        .into_iter()
        .find(|n| n.path == plan.path)
        .unwrap();
    assert_eq!(note.note_type.as_deref(), Some("Book"));
    let author = note.props.iter().find(|p| p.key == "author").unwrap();
    assert_eq!(author.ty, monk_core::PropType::Link);

    // Again: the note exists, so nothing is planned.
    let err = app
        .plan_typed_note("Book", "The Dispossessed", &Default::default())
        .unwrap_err();
    assert!(err.to_string().contains("already exists"), "{err}");
    // An undefined type still works: no folder, no template.
    let plan = app
        .plan_typed_note("Movie", "Alien", &Default::default())
        .unwrap();
    assert_eq!(plan.path, "Alien.md");
    assert_eq!(plan.text, "---\ntype: Movie\n---\n# Alien\n");
    assert_eq!(plan.ops.len(), 1);
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// The example reading list gives the rows Obsidian's Bases give for it:
/// expected by hand from Obsidian's documented semantics (filters, sort
/// with empty values last, manual group order, summaries over the shown
/// rows, `this` as the embedding note).
#[test]
fn the_example_reading_list_matches_obsidian() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/vault"),
        root,
    );
    fs::write(
        root.join(".monk/config.toml"),
        "[graph]\nrelate_bin = \"/nonexistent/relate\"\n",
    )
    .unwrap();
    let app = App::open(root).unwrap();
    let titles = |r: &monk_vault::base::BaseResult, at: &[usize]| -> Vec<String> {
        at.iter().map(|&i| r.rows[i].title.clone()).collect()
    };
    let all_rows =
        |r: &monk_vault::base::BaseResult| titles(r, &(0..r.rows.len()).collect::<Vec<_>>());

    let all = app.base("Reading.base", Some("All books")).unwrap();
    assert_eq!(
        all_rows(&all),
        ["Dune", "The Left Hand of Darkness", "Hyperion", "Piranesi"]
    );
    let sums: Vec<_> = all
        .summaries
        .iter()
        .map(|s| (s.key.as_str(), s.value.clone()))
        .collect();
    assert_eq!(
        sums,
        [
            ("file.name", json!(4)),
            ("note.rating", json!(14.0 / 3.0)),
            ("note.finished", json!("2026-12-03")),
        ]
    );
    assert!(all.warnings.is_empty(), "{:?}", all.warnings);

    let board = app.base("Reading.base", Some("Board")).unwrap();
    let cols: Vec<_> = board
        .groups
        .iter()
        .map(|g| {
            (
                g.label.clone(),
                titles(&board, &g.rows),
                g.summaries[0].value.clone(),
            )
        })
        .collect();
    assert_eq!(
        cols,
        [
            ("todo".to_owned(), vec!["Piranesi".to_owned()], json!(0)),
            ("reading".to_owned(), vec!["Hyperion".to_owned()], json!(0)),
            (
                "done".to_owned(),
                vec!["Dune".to_owned(), "The Left Hand of Darkness".to_owned()],
                json!(2)
            ),
        ]
    );

    let unread = app.base("Reading.base", Some("Unread")).unwrap();
    assert_eq!(all_rows(&unread), ["Hyperion", "Piranesi"]);

    let finished = app.base("Reading.base", Some("Finished")).unwrap();
    let days: Vec<_> = finished
        .days
        .iter()
        .map(|d| (d.date.clone(), titles(&finished, &d.rows)))
        .collect();
    assert_eq!(
        days,
        [
            ("2026-11-28".to_owned(), vec!["Dune".to_owned()]),
            (
                "2026-12-03".to_owned(),
                vec!["The Left Hand of Darkness".to_owned()]
            ),
        ]
    );
    assert_eq!(
        titles(&finished, &finished.undated),
        ["Hyperion", "Piranesi"]
    );

    let by_author = app.base_block("People/Frank Herbert.md", 0, None).unwrap();
    assert_eq!(all_rows(&by_author), ["Dune"]);
    assert!(app.base_block("People/Frank Herbert.md", 1, None).is_err());
}

#[test]
fn periodic_notes_follow_obsidian_settings() {
    let (dir, app) = vault();
    let root = dir.path();
    fs::write(
        root.join("Templates/Weekly.md"),
        "# {{title}}\nMonday {{monday:D MMM}}, from {{date}}\n",
    )
    .unwrap();
    let week = app
        .periodic(monk_app::Period::Week, Some("2026-12-09"))
        .unwrap();
    assert_eq!(week.path, "Daily/2026-W50.md");
    assert_eq!(week.text, "# 2026-W50\nMonday 7 Dec, from 2026-12-06\n");
    let month = app
        .periodic(monk_app::Period::Month, Some("2026-12-09"))
        .unwrap();
    assert_eq!(
        (month.path.as_str(), month.text.as_str()),
        ("Daily/2026-12.md", "# 2026-12\n\n")
    );

    fs::create_dir_all(root.join(".obsidian")).unwrap();
    fs::write(
        root.join(".obsidian/daily-notes.json"),
        r#"{"folder": "Journal", "format": "YYYY/MM/DD", "template": "Templates/Day"}"#,
    )
    .unwrap();
    fs::write(root.join("Templates/Day.md"), "{{date:dddd}} {{title}}\n").unwrap();
    let day = app.daily(Some("2026-12-09")).unwrap();
    assert_eq!(day.path, "Journal/2026/12/09.md");
    assert_eq!(day.text, "Wednesday 09\n");
    let note = monk_vault::Vault::open(root)
        .unwrap()
        .scan()
        .unwrap()
        .notes
        .into_iter()
        .find(|n| n.path == day.path)
        .unwrap();
    assert_eq!(note.days[0].day, "2026-12-09");
    assert_eq!(note.days[0].via, "daily");
}

#[test]
fn templates_take_types_prompts_and_unique_names() {
    let (dir, app) = vault();
    let root = dir.path();
    fs::write(
        root.join("Templates/Book.md"),
        "---\nstatus: todo\n---\n# {{title}} ({{type}})\nBy {{prompt:Who wrote it?}}. {{prompt:Why read it?}}\n",
    )
    .unwrap();
    assert_eq!(
        app.template_prompts(Some("Book")),
        ["Who wrote it?", "Why read it?"]
    );
    let vars = [("Who wrote it?".to_owned(), "Ursula K. Le Guin".to_owned())].into();
    let plan = app
        .plan_typed_note("Book", "The Dispossessed", &vars)
        .unwrap();
    assert!(
        plan.text
            .ends_with("# The Dispossessed (Book)\nBy Ursula K. Le Guin. \n"),
        "{}",
        plan.text
    );
    assert_eq!(plan.unanswered, ["Why read it?"]);

    let z = app.plan_zettel("Atomic idea", &Default::default()).unwrap();
    let name = z.path.strip_suffix(" Atomic idea.md").unwrap();
    assert!(
        name.len() == 12 && name.chars().all(|c| c.is_ascii_digit()),
        "{}",
        z.path
    );
    assert_eq!(z.text, "# Atomic idea\n");
    // A taken name moves on a minute.
    fs::write(root.join(&z.path), "taken").unwrap();
    let next = app.plan_zettel("Atomic idea", &Default::default()).unwrap();
    assert_ne!(next.path, z.path);

    fs::create_dir_all(root.join(".obsidian")).unwrap();
    fs::write(
        root.join(".obsidian/zk-prefixer.json"),
        r#"{"folder": "Zettel", "format": "YYYYMMDD", "template": ""}"#,
    )
    .unwrap();
    let z = app.plan_zettel("", &Default::default()).unwrap();
    assert!(z.path.starts_with("Zettel/") && z.path.len() == "Zettel/20261209.md".len());
    assert_eq!(z.text, "");
    app.create_typed_note(&z).unwrap();
    assert!(root.join(&z.path).is_file());
}

#[test]
fn embeds_show_notes_sections_blocks_and_files() {
    use monk_app::embed::{Embed, Media};
    let (dir, app) = vault();
    let root = dir.path();
    fs::create_dir_all(root.join("media")).unwrap();
    fs::write(root.join("media/talk.mp4"), b"video").unwrap();
    fs::write(
        root.join("Spice.md"),
        "# Spice\n\n## Uses\n\nTravel. ^travel\n\n## Risks\n\nAddiction.\n",
    )
    .unwrap();
    app.refresh().unwrap();

    match app.embed("Spice#Uses") {
        Embed::Note {
            path, text, line, ..
        } => {
            assert_eq!(path, "Spice.md");
            assert_eq!(line, 3);
            // Block ids stay in the Markdown; the renderer hides them.
            assert_eq!(text, "## Uses\n\nTravel. ^travel\n");
        }
        other => panic!("{other:?}"),
    }
    match app.embed("Spice#^travel") {
        Embed::Note { text, .. } => assert_eq!(text, "Travel.\n"),
        other => panic!("{other:?}"),
    }
    match app.embed("Dune") {
        Embed::Note { title, text, .. } => {
            assert_eq!(title, "Dune");
            assert!(text.starts_with("# Dune"));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(app.embed("Spice#Nope"), Embed::NoPart { .. }));
    assert_eq!(app.embed("Nowhere"), Embed::Missing);
    assert_eq!(
        app.embed("talk.mp4"),
        Embed::File {
            path: "media/talk.mp4".into(),
            kind: Media::Video
        }
    );
    let abs = app.asset_path("media/talk.mp4").unwrap();
    assert!(abs.ends_with("media/talk.mp4"));
    assert!(app.asset_path(".monk/config.toml").is_err());
    assert!(app.asset_path("../x").is_err());
}

#[test]
fn panes_links_mentions_versions_bookmarks_and_recent() {
    let (dir, app) = vault();
    let root = dir.path();
    fs::write(
        root.join("Spice.md"),
        "Arrakis has spice. See [[Dune]] and [[Nowhere]].\n",
    )
    .unwrap();
    app.refresh().unwrap();

    let out = app.outgoing("Spice.md");
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].path.as_deref(), Some("Books/Dune.md"));
    assert_eq!(out[1].path, None);

    let mentions = app.mentions("Arrakis.md");
    assert!(
        mentions.iter().any(|m| m.path == "Spice.md"),
        "{mentions:?}"
    );

    // A saved version comes back through a reviewed patch.
    let (old, hash) = (fs::read_to_string(root.join("Arrakis.md")).unwrap(), {
        let doc = app.read("Arrakis.md").unwrap();
        doc.hash
    });
    app.save("Arrakis.md", Some(&hash), "Rewritten.\n").unwrap();
    let versions = app.versions("Arrakis.md").unwrap();
    let first = versions
        .iter()
        .find(|v| {
            app.version_diff("Arrakis.md", &v.hash)
                .is_ok_and(|d| !d.is_empty())
        })
        .unwrap();
    assert!(matches!(
        app.restore_version("Arrakis.md", &first.hash).unwrap(),
        monk_vault::Applied::Written
    ));
    assert_eq!(fs::read_to_string(root.join("Arrakis.md")).unwrap(), old);

    assert!(app.toggle_bookmark("Spice.md").unwrap());
    assert!(app.toggle_bookmark("Reading.base").unwrap());
    assert_eq!(app.bookmarks(), ["Spice.md", "Reading.base"]);
    assert!(!app.toggle_bookmark("Spice.md").unwrap());
    assert_eq!(app.bookmarks(), ["Reading.base"]);

    app.touch_recent("A.md").unwrap();
    app.touch_recent("B.md").unwrap();
    app.touch_recent("A.md").unwrap();
    assert_eq!(app.recent_files(), ["A.md", "B.md"]);
    assert!(
        app.random_note(Some("Spice.md"))
            .is_some_and(|p| p != "Spice.md")
    );
}

#[test]
fn a_board_drag_changes_exactly_one_key() {
    let (dir, app) = vault();
    let root = dir.path();
    fs::write(
        root.join("Books/Dune.md"),
        "---\nstatus: todo\nrating: 5\ntags: [scifi]\n---\n# Dune\nSee [[Arrakis]].\n",
    )
    .unwrap();
    app.refresh().unwrap();
    let before = fs::read_to_string(root.join("Books/Dune.md")).unwrap();
    app.move_card("Books/Dune.md", "note.status", &json!("done"))
        .unwrap();
    let after = fs::read_to_string(root.join("Books/Dune.md")).unwrap();
    let changed: Vec<(&str, &str)> = before
        .lines()
        .zip(after.lines())
        .filter(|(a, b)| a != b)
        .collect();
    assert_eq!(changed, [("status: todo", "status: done")]);
    assert_eq!(before.lines().count(), after.lines().count());

    // A cell edit reads the text as the property's type.
    app.set_cell("Books/Dune.md", "note.rating", "4").unwrap();
    assert!(
        fs::read_to_string(root.join("Books/Dune.md"))
            .unwrap()
            .contains("rating: 4\n")
    );
    assert!(
        app.set_cell("Books/Dune.md", "note.rating", "four")
            .is_err()
    );
    assert!(app.set_cell("Books/Dune.md", "file.name", "x").is_err());
}

#[test]
fn a_workspace_survives_a_restart() {
    use monk_app::layout::{Direction, Layout};
    let (dir, app) = vault();
    let mut l = Layout::default();
    l.open("Books/Dune.md");
    l.open_in_tab("Reading.base");
    l.split(Direction::Down);
    l.open_in_tab("Arrakis.md");
    l.toggle_stacked();
    app.save_layout(&l).unwrap();
    let mut reading = Layout::default();
    reading.open("Reading.base");
    app.save_named_layout(" Reading ", &reading).unwrap();
    assert!(app.save_named_layout("  ", &reading).is_err());
    drop(app);

    let app = App::open(dir.path()).unwrap();
    assert_eq!(app.layout(), l);
    assert_eq!(app.layout_names(), ["Reading"]);
    assert_eq!(app.named_layout("Reading"), Some(reading));
    // A file gone since: its tab is dropped.
    fs::remove_file(dir.path().join("Arrakis.md")).unwrap();
    let restored = app.layout();
    assert_eq!(restored.panes[1].tabs, ["Reading.base"]);
    app.delete_named_layout("Reading").unwrap();
    assert!(app.layout_names().is_empty());
    // Recent files and the layout share the file; one keeps the other.
    app.touch_recent("Books/Dune.md").unwrap();
    assert_eq!(app.workspace().layout, Some(l));
}

#[test]
fn a_bad_entry_in_the_workspace_file_loses_only_itself() {
    let (dir, app) = vault();
    let file = dir.path().join(".monk/workspace.json");
    let good = json!({"panes": [{"tabs": ["Books/Dune.md"], "active": 0, "stacked": false}],
                      "active": 0, "direction": "right"});
    let bad = json!({"panes": [], "active": 0, "direction": "up"});
    fs::write(
        &file,
        json!({"recent": ["Books/Dune.md", 3], "layout": bad, "saved": {"good": good, "bad": bad}})
            .to_string(),
    )
    .unwrap();
    assert_eq!(app.recent_files(), ["Books/Dune.md"]);
    assert_eq!(app.layout_names(), ["good"]);
    app.touch_recent("Arrakis.md").unwrap();
    assert_eq!(
        app.layout_names(),
        ["good"],
        "a save keeps what was readable"
    );

    // A file that is not JSON at all is kept aside before it is replaced.
    fs::write(&file, "{ not json").unwrap();
    assert!(app.recent_files().is_empty());
    app.touch_recent("Arrakis.md").unwrap();
    let kept = fs::read_to_string(dir.path().join(".monk/workspace.broken.json")).unwrap();
    assert_eq!(kept, "{ not json");
    assert_eq!(app.recent_files(), ["Arrakis.md"]);
}

#[test]
fn the_graph_view_runs_typed_and_saved_queries_read_only() {
    use monk_app::graph::GraphQuery;
    let have_relate = std::process::Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !have_relate {
        eprintln!("skipping: `relate` not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(
        root.join(".monk/config.toml"),
        "[graph]\nserve = false\n[queries]\nbooks = \"MATCH (n:Note) WHERE 'book' IN n.tags RETURN n.id AS id\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("Books")).unwrap();
    fs::write(
        root.join("Books/Dune.md"),
        "#book\nSee [[Arrakis]] and [[Herbert]].",
    )
    .unwrap();
    fs::write(
        root.join("Arrakis.md"),
        "Desert in [[Dune]]. Near [[Giedi]].",
    )
    .unwrap();
    fs::write(root.join("Giedi.md"), "Far away.").unwrap();
    fs::write(root.join("Alone.md"), "No links.").unwrap();
    let app = App::open(root).unwrap();
    assert!(app.has_graph());

    let all = app.graph_view(&GraphQuery::default()).unwrap();
    let labels: Vec<&str> = all.nodes.iter().map(|n| n.label.as_str()).collect();
    for l in ["Dune", "Arrakis", "Giedi", "Alone"] {
        assert!(labels.contains(&l), "{l} in {labels:?}");
    }
    assert!(!all.edges.is_empty());

    // Around a note, one link out.
    let near = app
        .graph_view(&GraphQuery {
            center: Some("Arrakis.md".into()),
            depth: 1,
            ..GraphQuery::default()
        })
        .unwrap();
    let labels: Vec<&str> = near.nodes.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(near.center, Some(0));
    assert!(
        labels.contains(&"Giedi") && !labels.contains(&"Alone"),
        "{labels:?}"
    );

    // A saved query by name, and the same typed.
    let books = app
        .graph_view(&GraphQuery {
            query: "books".into(),
            ..GraphQuery::default()
        })
        .unwrap();
    let notes: Vec<&str> = books
        .nodes
        .iter()
        .filter(|n| n.path.is_some())
        .map(|n| n.label.as_str())
        .collect();
    assert_eq!(notes, ["Dune"]);

    // A typed write is refused: the handle is read-only.
    let write = app.graph_view(&GraphQuery {
        query: "CREATE (n:Note {id: 'x'}) RETURN n.id AS id".into(),
        ..GraphQuery::default()
    });
    assert!(write.is_err(), "{write:?}");
    let again = app.graph_view(&GraphQuery::default()).unwrap();
    assert_eq!(again.nodes.len(), all.nodes.len());
}

#[test]
fn canvas_edits_save_hash_checked() {
    use monk_app::canvas;
    let (dir, app) = vault();
    fs::write(
        dir.path().join("Board.canvas"),
        "{\"nodes\":[{\"id\":\"a\",\"type\":\"text\",\"x\":0,\"y\":0,\"width\":100,\"height\":50,\"text\":\"A\"}],\"edges\":[]}",
    )
    .unwrap();
    let mut doc = app.canvas("Board.canvas").unwrap();
    let id = canvas::add_text(&mut doc.canvas, 300.0, 0.0, "B", 7);
    canvas::connect(&mut doc.canvas, "a", &id, 8).unwrap();
    assert!(matches!(
        app.save_canvas(&doc).unwrap(),
        Saved::Written { .. }
    ));
    let back = app.canvas("Board.canvas").unwrap();
    assert_eq!(back.canvas, doc.canvas);
    assert!(
        fs::read_to_string(dir.path().join("Board.canvas"))
            .unwrap()
            .contains("\t\"nodes\"")
    );
    // The file changed since `doc` was read: not overwritten.
    canvas::move_node(&mut doc.canvas, "a", 5.0, 5.0);
    assert!(matches!(
        app.save_canvas(&doc).unwrap(),
        Saved::Conflict { .. }
    ));
    assert_eq!(app.canvas("Board.canvas").unwrap().canvas, back.canvas);
    // History has the version before the edit.
    assert!(!app.versions("Board.canvas").unwrap().is_empty());
    fs::write(dir.path().join("Bad.canvas"), "not json").unwrap();
    assert!(app.canvas("Bad.canvas").is_err());
}

#[test]
fn pdf_highlights_go_to_a_sidecar_note() {
    use monk_app::pdf::Highlight;
    let (dir, app) = vault();
    fs::create_dir_all(dir.path().join("Papers")).unwrap();
    fs::write(dir.path().join("Papers/x.pdf"), b"%PDF-1.4\n").unwrap();
    app.refresh().unwrap();
    assert!(app.highlights("Papers/x.pdf").is_empty());
    let h = |page, quote: &str| Highlight {
        page,
        quote: quote.into(),
        note: "why it matters".into(),
    };
    let path = app
        .add_highlight("Papers/x.pdf", &h(2, "A passage."))
        .unwrap();
    assert_eq!(path, "Papers/x.highlights.md");
    app.add_highlight("Papers/x.pdf", &h(5, "Another."))
        .unwrap();
    assert_eq!(
        app.highlights("Papers/x.pdf"),
        [h(2, "A passage."), h(5, "Another.")]
    );
    // A plain note: typed, linked to its PDF, in the note list.
    let text = fs::read_to_string(dir.path().join(&path)).unwrap();
    assert!(text.starts_with("---\ntype: Highlights\nsource: \"[[Papers/x.pdf]]\"\n---\n"));
    assert!(app.note_index().iter().any(|n| n.path == path));
    assert!(app.add_highlight("Papers/x.pdf", &h(0, "x")).is_err());
    assert!(
        app.add_highlight(
            "Papers/x.pdf",
            &Highlight {
                page: 1,
                quote: " ".into(),
                note: String::new()
            }
        )
        .is_err()
    );
}

#[test]
fn css_snippets_toggle_and_refuse_remote_loads() {
    let (dir, app) = vault();
    let snippets = dir.path().join(".monk/snippets");
    fs::create_dir_all(&snippets).unwrap();
    fs::write(
        snippets.join("wide.css"),
        ".editor > * { max-width: 1000px; }",
    )
    .unwrap();
    fs::write(
        snippets.join("font.css"),
        "@import url(https://fonts.example/x.css);",
    )
    .unwrap();
    fs::write(snippets.join("notes.txt"), "not a snippet").unwrap();
    let names: Vec<String> = app.snippets().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["font", "wide"]);
    assert!(app.snippet_css().is_empty(), "nothing is on yet");

    app.set_snippet("wide", true).unwrap();
    app.set_snippet("font", true).unwrap();
    let css = app.snippet_css();
    assert!(css.contains("max-width: 1000px"));
    assert!(!css.contains("@import"), "the refused one stays out");
    let font = app
        .snippets()
        .into_iter()
        .find(|s| s.name == "font")
        .unwrap();
    assert!(
        font.enabled
            && font
                .problem
                .as_deref()
                .is_some_and(|p| p.contains("imports"))
    );

    // The config keeps its other keys and comments.
    let config = fs::read_to_string(dir.path().join(".monk/config.toml")).unwrap();
    assert!(config.contains("relate_bin = \"/nonexistent/relate\""));
    assert!(
        config.contains("snippets = [\"font\", \"wide\"]"),
        "{config}"
    );
    app.set_snippet("wide", false).unwrap();
    assert!(app.snippet_css().is_empty());
}

#[test]
fn chart_blocks_and_dataview_conversion() {
    let (dir, app) = vault();
    // A chart block over notes runs with no graph at all.
    let out = app
        .chart_block(
            "Arrakis.md",
            "filters: 'status != null'\nchart: pie\nx: status\n",
            Some(false),
        )
        .unwrap();
    assert_eq!(out.data.categories, ["todo"]);
    assert!(out.svg.starts_with("<svg"));
    // A Cypher chart says it needs the graph.
    let e = app
        .chart_block(
            "Arrakis.md",
            "cypher: MATCH (n) RETURN n.id AS id\nx: id\n",
            None,
        )
        .unwrap_err();
    assert!(e.to_string().contains("needs the harness graph"), "{e}");

    // Dataview queries become base views only after review.
    fs::write(
        dir.path().join("Shelf.md"),
        "```dataview\nLIST FROM \"Books\" WHERE status = \"todo\"\n```\n",
    )
    .unwrap();
    app.refresh().unwrap();
    let plan = app.plan_dataview(false).unwrap();
    assert_eq!(plan.files.len(), 1);
    assert!(
        plan.summary.starts_with("1 query in 1 note(s)"),
        "{}",
        plan.summary
    );
    assert!(
        fs::read_to_string(dir.path().join("Shelf.md"))
            .unwrap()
            .contains("```dataview"),
        "nothing is written by planning"
    );
    let done = app.apply_plan(&plan).unwrap();
    assert_eq!(done.written, ["Shelf.md"]);
    let r = app.base_block("Shelf.md", 0, None).unwrap();
    let names: Vec<_> = r.rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(names, ["Dune"]);
}

#[test]
fn answers_save_as_base_files_and_notes_after_review() {
    let (dir, app) = vault();
    let plan = app
        .plan_save_base(
            "chart",
            "filters: 'status != null'\nchart: pie\nx: status\ntitle: By status\n",
        )
        .unwrap();
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].path, "By status.base");
    assert!(plan.files[0].new);
    assert!(
        !dir.path().join("By status.base").exists(),
        "planning writes nothing"
    );
    app.apply_plan(&plan).unwrap();
    let r = app.base("By status.base", None).unwrap();
    assert!(r.chart.is_some());
    // The same name again gets a number.
    let again = app
        .plan_save_base("chart", "chart: pie\nx: status\ntitle: By status\n")
        .unwrap();
    assert_eq!(again.files[0].path, "By status 2.base");
    assert!(
        app.plan_save_base("chart", "cypher: MATCH (n) RETURN n\n")
            .is_err()
    );

    let plan = app
        .plan_answer_note(
            "What is Arrakis?",
            "A desert planet [[Arrakis]], not [[Ghost]].",
        )
        .unwrap();
    assert_eq!(plan.files[0].path, "Answers/What is Arrakis.md");
    assert_eq!(plan.notes.len(), 1, "{:?}", plan.notes);
    app.apply_plan(&plan).unwrap();
    let text = fs::read_to_string(dir.path().join("Answers/What is Arrakis.md")).unwrap();
    assert!(text.contains("question: \"What is Arrakis?\""), "{text}");
    assert!(text.contains("sources:\n  - \"[[Arrakis]]\""), "{text}");
}

#[test]
fn reports_are_requested_over_a_scope_and_flag_changed_sources() {
    use monk_agent::report::{Kind, Scope};
    let (dir, app) = vault();
    let req = app
        .report_request(Kind::Faq, "", &Scope::Folder("Books".into()))
        .unwrap();
    assert_eq!(req.sources, ["Books/Dune.md"]);
    assert_eq!(req.path, "Reports/FAQ folder Books.md");
    assert!(
        req.question
            .contains("Write a faq titled \"FAQ: folder: Books\""),
        "{}",
        req.question
    );
    assert!(req.digest.contains("1 note(s)"), "{}", req.digest);
    // The base view's rows are a scope too.
    let base = app
        .report_request(
            Kind::Briefing,
            "Reading",
            &Scope::Base {
                path: "Reading.base".into(),
                view: Some("Board".into()),
            },
        )
        .unwrap();
    assert_eq!(base.sources, ["Books/Dune.md"]);
    assert!(
        app.report_request(Kind::Faq, "", &Scope::Tag("none".into()))
            .is_err()
    );

    // A report written before its source changed says so.
    fs::create_dir_all(dir.path().join("Reports")).unwrap();
    fs::write(
        dir.path().join("Reports/Old.md"),
        "---\ntype: Report\nkind: faq\ngenerated_at: 2000-01-01T00:00:00\nsources:\n  - \"[[Books/Dune]]\"\n---\n# Old\n\nDune [[Dune]], ghost [[Ghost]].\n",
    )
    .unwrap();
    app.refresh().unwrap();
    let status = app.report_status("Reports/Old.md").unwrap();
    assert_eq!(status.check.stale, ["Books/Dune.md"]);
    assert_eq!(
        status.summary().unwrap(),
        "1 source changed since this report; 1 citation leads nowhere"
    );
    assert!(app.report_status("Arrakis.md").is_none());
    let page = app.export_infographic("Reports/Old.md", false).unwrap();
    assert!(page.starts_with(dir.path().join(".monk/exports")));
    let html = fs::read_to_string(&page).unwrap();
    assert!(html.contains("class=\"export infographic\""), "{html}");
    // The app's view shows what the page shows.
    let ig = app.infographic("Reports/Old.md").unwrap();
    assert_eq!(ig.kind.as_deref(), Some("FAQ"));
    assert_eq!(ig.sources[0].path, "Books/Dune.md");
    let tiles: Vec<_> = ig
        .tiles
        .iter()
        .map(|t| (t.value.as_str(), t.label.as_str()))
        .collect();
    assert_eq!(tiles, [("1", "sources"), ("1", "citations")]);
    assert!(!ig.summary.is_empty());
    assert!(app.infographic("Nope.md").is_err());
    let q = app.report_regenerate("Reports/Old.md").unwrap();
    assert!(
        q.contains("these changed since it was written: [[Books/Dune]]"),
        "{q}"
    );
    assert!(q.contains("[[Ghost]]") && q.contains("propose_edit"), "{q}");
}

#[test]
fn a_batch_rereads_only_its_files_and_syncs_the_graph() {
    let have_relate = std::process::Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !have_relate {
        eprintln!("skipping: `relate` not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(root.join(".monk/config.toml"), "[graph]\nserve = false\n").unwrap();
    fs::write(root.join("Dune.md"), "# Dune\n## Plot\nSee [[Arrakis]].").unwrap();
    fs::write(root.join("Arrakis.md"), "Desert.").unwrap();
    let app = App::open(root).unwrap();
    assert!(app.has_graph());

    fs::write(root.join("Giedi.md"), "Far from [[Dune#Plot]].").unwrap();
    fs::remove_file(root.join("Arrakis.md")).unwrap();
    let batch = monk_vault::Batch {
        paths: ["Giedi.md".into(), "Arrakis.md".into()].into(),
        rescan: false,
    };
    let mut changed = app.refresh_batch(&batch).unwrap();
    changed.sort();
    assert_eq!(changed, ["Arrakis.md", "Giedi.md"]);
    let ids: Vec<String> = app.note_index().into_iter().map(|n| n.id).collect();
    assert_eq!(ids, ["Dune", "Giedi"]);

    let relate = monk_graph::Relate::new("relate", root.join(".monk/graph")).read_only();
    let rows = relate
        .query(
            "MATCH (g:Note {id: 'Giedi'})-[:REFERS_TO]->(h:Heading)
             OPTIONAL MATCH (m:Missing {name: 'Arrakis'})
             RETURN h.id AS h, m IS NOT NULL AS missing",
            &monk_graph::Params::new(),
        )
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["h"], "Dune#Plot");
    assert_eq!(rows[0]["missing"], true);
}

#[test]
fn renames_are_reviewed_plans_that_keep_links_true() {
    let have_relate = std::process::Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !have_relate {
        eprintln!("skipping: `relate` not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(root.join(".monk/config.toml"), "[graph]\nserve = false\n").unwrap();
    fs::write(root.join("Dune.md"), "# Dune\n\n## Plot\n\nSpice.\n").unwrap();
    fs::write(
        root.join("Herbert.md"),
        "Wrote [[Dune]].\nSee [[Dune#Plot|the plot]] and [[Dune#Lost]].\n",
    )
    .unwrap();
    let app = App::open(root).unwrap();

    // Backlinks by section: the whole note, its heading, a heading it lacks.
    let groups = app.backlinks_by_section("Dune.md");
    let heads: Vec<(Option<&str>, bool, usize)> = groups
        .iter()
        .map(|g| (g.heading.as_deref(), g.found, g.links.len()))
        .collect();
    assert_eq!(
        heads,
        [
            (None, true, 1),
            (Some("Plot"), true, 1),
            (Some("Lost"), false, 1)
        ]
    );
    assert_eq!(
        groups[1].links[0].line,
        "See [[Dune#Plot|the plot]] and [[Dune#Lost]]."
    );

    // A heading rename: nothing written until the plan is applied.
    let plan = app.plan_rename_heading("Dune.md", "Plot", "Story").unwrap();
    assert_eq!(plan.files.len(), 2, "{plan:?}");
    assert!(
        fs::read_to_string(root.join("Dune.md"))
            .unwrap()
            .contains("## Plot")
    );
    app.apply_plan(&plan).unwrap();
    assert!(
        fs::read_to_string(root.join("Dune.md"))
            .unwrap()
            .contains("## Story")
    );
    assert!(
        fs::read_to_string(root.join("Herbert.md"))
            .unwrap()
            .contains("[[Dune#Story|the plot]]")
    );

    // A note rename to a new file name rewrites the links to it.
    let plan = app
        .plan_rename_note("Dune.md", "Books/Dune Messiah")
        .unwrap();
    app.apply_plan(&plan).unwrap();
    assert!(root.join("Books/Dune Messiah.md").exists());
    let herbert = fs::read_to_string(root.join("Herbert.md")).unwrap();
    assert!(
        herbert.contains("[[Dune Messiah]]") || herbert.contains("[[Books/Dune Messiah]]"),
        "{herbert}"
    );

    // Renamed outside Monk: the app finds the links left on the old name.
    fs::rename(
        root.join("Books/Dune Messiah.md"),
        root.join("Books/Arrakis.md"),
    )
    .unwrap();
    app.refresh().unwrap();
    let plan = app.plan_link_fixes().unwrap();
    assert_eq!(plan.files.len(), 1, "{plan:?}");
    app.apply_plan(&plan).unwrap();
    assert!(
        fs::read_to_string(root.join("Herbert.md"))
            .unwrap()
            .contains("Arrakis")
    );
    assert!(app.plan_link_fixes().unwrap().files.is_empty());
}

#[test]
fn a_note_is_promoted_from_the_app_after_a_dry_run() {
    let have_relate = std::process::Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !have_relate {
        eprintln!("skipping: `relate` not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lab");
    let store = dir.path().join("memory/graph");
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(
        root.join(".monk/config.toml"),
        format!(
            "[graph]\nserve = false\n[memory]\nstore = {:?}\nbackup_every_hours = 24\nkeep_snapshots = 1\n",
            store.display().to_string()
        ),
    )
    .unwrap();
    fs::write(
        root.join("Idea.md"),
        "---\ntags: [evergreen]\n---\n# Idea\n\nSee [[Other]].\n",
    )
    .unwrap();
    fs::write(root.join("Other.md"), "# Other\n").unwrap();
    let app = App::open(&root).unwrap();

    let view = app.memory_view();
    assert!(!view.exists && view.vaults.is_empty());
    assert_eq!(view.vault, "lab");
    assert!(view.schedule.as_deref().unwrap().contains("as a snapshot"));
    assert!(!view.neo4j && view.password.is_none());
    assert!(app.memory_snapshot().is_err(), "nothing to snapshot yet");

    let preview = app.plan_promote("Idea.md").unwrap();
    assert_eq!(
        (preview.key.as_str(), preview.outcome, preview.tags),
        ("lab:Idea", "new", 1)
    );
    assert!(!store.exists(), "a dry run writes nothing");
    assert!(!app.is_promoted("Idea.md"));

    assert_eq!(app.promote("Idea.md").unwrap(), "lab:Idea promoted (new)");
    assert!(app.is_promoted("Idea.md"));
    assert!(!app.is_promoted("Other.md"));
    assert_eq!(app.plan_promote("Idea.md").unwrap().outcome, "updated");
    let view = app.memory_view();
    assert_eq!(view.vaults.len(), 1);
    assert_eq!(
        (view.vaults[0].vault.as_str(), view.vaults[0].notes),
        ("lab", 1)
    );

    // Backups: a snapshot without Neo4j, pruned to keep_snapshots; the
    // schedule runs once, then is not due.
    assert!(
        app.memory_backup_now()
            .unwrap()
            .starts_with("snapshot of long-term memory")
    );
    assert!(app.memory_backup_if_due().unwrap().is_some());
    assert_eq!(app.memory_backup_if_due().unwrap(), None);
    let view = app.memory_view();
    assert_eq!(view.snapshots.len(), 1, "{:?}", view.snapshots);
    assert!(app.plan_promote("Missing.md").is_err());
}

#[test]
fn a_github_issue_becomes_a_note_after_review_and_updates_it_later() {
    use monk_app::github::{Kind, Thread};
    let (dir, app) = vault();
    let mut thread: Thread = serde_json::from_value(json!({
        "number": 12, "title": "Links break on rename", "body": "It happens.",
        "author": {"login": "ada"}, "state": "OPEN", "labels": [{"name": "bug"}],
        "createdAt": "2026-12-01T10:00:00Z", "url": "https://github.com/me/notes/issues/12",
        "comments": []
    }))
    .unwrap();
    let plan = app
        .plan_github_note("me/notes", Kind::Issue, &thread)
        .unwrap();
    assert_eq!(plan.files.len(), 1);
    let path = plan.files[0].path.clone();
    assert_eq!(path, "GitHub/notes 12 Links break on rename.md");
    assert!(plan.files[0].new);
    assert!(!dir.path().join(&path).exists(), "planning writes nothing");
    app.apply_plan(&plan).unwrap();
    let text = fs::read_to_string(dir.path().join(&path)).unwrap();
    assert!(text.contains("github: \"me/notes#12\""), "{text}");

    // Moved and renamed by the user, then imported again: the same note
    // is brought up to date, with a diff to review.
    fs::create_dir_all(dir.path().join("Work")).unwrap();
    fs::rename(
        dir.path().join(&path),
        dir.path().join("Work/Rename bug.md"),
    )
    .unwrap();
    app.refresh().unwrap();
    thread.state = "CLOSED".into();
    let plan = app
        .plan_github_note("me/notes", Kind::Issue, &thread)
        .unwrap();
    assert_eq!(plan.files[0].path, "Work/Rename bug.md");
    assert!(!plan.files[0].new);
    app.apply_plan(&plan).unwrap();
    let text = fs::read_to_string(dir.path().join("Work/Rename bug.md")).unwrap();
    assert!(text.contains("state: \"closed\""), "{text}");
}
