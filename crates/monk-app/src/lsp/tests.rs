//! The window's language servers against the fake server (`monk_lsp::fake`):
//! trust first, then problems, completion, hover, definition, references,
//! rename and code actions reviewed as file changes, formatting.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use super::*;

const WAIT: Duration = Duration::from_secs(5);

const MAIN: &str = "fn main() {\n    bad();\n    helper();\n}\n";
const OTHER: &str = "use crate::helper;\n\nfn helper() {}   \n";

struct Setup {
    dir: tempfile::TempDir,
    cfg: tempfile::TempDir,
    _bin: tempfile::TempDir,
    _data: tempfile::TempDir,
    lsp: Lsp,
    app: App,
    updates: mpsc::Receiver<Update>,
    starts: Arc<AtomicUsize>,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), "[package]\n").unwrap();
    std::fs::write(dir.path().join("src/main.rs"), MAIN).unwrap();
    std::fs::write(dir.path().join("src/other.rs"), OTHER).unwrap();
    let cfg = tempfile::tempdir().unwrap();
    // A `rust-analyzer` on PATH (the starter connects to the fake instead).
    let bin = tempfile::tempdir().unwrap();
    let program = bin.path().join("rust-analyzer");
    std::fs::write(&program, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = starts.clone();
    let starter: Starter = Arc::new(move |spec, root, sink| {
        counted.fetch_add(1, Ordering::SeqCst);
        assert_eq!(spec.name, "rust-analyzer");
        monk_lsp::fake::start("utf-16", root, spec.settings.clone(), sink).map(|(c, _)| c)
    });
    let (tx, updates) = mpsc::channel();
    let tx = Mutex::new(tx);
    let lsp = Lsp::with(
        dir.path(),
        cfg.path(),
        Some(bin.path().as_os_str().to_owned()),
        starter,
        Arc::new(move |u| {
            let _ = tx.lock().unwrap().send(u);
        }),
    );
    let data = tempfile::tempdir().unwrap();
    let app = App::open_project_in(dir.path(), data.path()).unwrap();
    Setup {
        dir,
        cfg,
        _bin: bin,
        _data: data,
        lsp,
        app,
        updates,
        starts,
    }
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let until = Instant::now() + WAIT;
    while Instant::now() < until {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}");
}

fn ask<T: Send + 'static>(f: impl FnOnce(Box<dyn FnOnce(T) + Send>)) -> T {
    let (tx, rx) = mpsc::channel();
    f(Box::new(move |v| {
        let _ = tx.send(v);
    }));
    rx.recv_timeout(WAIT).expect("an answer")
}

/// Trusted, with both files open and the server running.
fn running() -> Setup {
    let s = setup();
    s.lsp.opened("src/main.rs", "rust", MAIN);
    s.lsp.answer_trust(true).unwrap();
    s.lsp.opened("src/other.rs", "rust", OTHER);
    wait_for("the server", || s.lsp.serves("src/main.rs"));
    wait_for("problems", || !s.lsp.problems("src/main.rs").is_empty());
    s
}

#[test]
fn servers_start_only_in_a_trusted_folder() {
    let s = setup();
    s.lsp.opened("src/main.rs", "rust", MAIN);
    assert_eq!(s.lsp.trust_question().as_deref(), Some("rust-analyzer"));
    assert!(matches!(s.updates.recv_timeout(WAIT), Ok(Update::Status)));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        s.starts.load(Ordering::SeqCst),
        0,
        "nothing runs before trust"
    );
    assert!(s.lsp.status().is_empty());

    s.lsp.answer_trust(true).unwrap();
    assert_eq!(s.lsp.trust_question(), None);
    wait_for("problems", || !s.lsp.problems("src/main.rs").is_empty());
    assert_eq!(s.starts.load(Ordering::SeqCst), 1);
    let p = &s.lsp.problems("src/main.rs")[0];
    assert_eq!(&MAIN[p.from..p.to], "bad");
    assert_eq!((p.line, p.column, p.severity), (2, 5, Severity::Error));
    let trusted = std::fs::read_to_string(s.cfg.path().join("trust.toml")).unwrap();
    assert!(trusted.contains(&*s.dir.path().canonicalize().unwrap().to_string_lossy()));
    let status = s.lsp.status();
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].name, "rust-analyzer");
    assert_eq!(
        status[0].root,
        s.dir.path().canonicalize().unwrap(),
        "the Cargo.toml folder"
    );

    // A second file of the same server uses the same one.
    s.lsp.opened("src/other.rs", "rust", OTHER);
    // A file without a server needs nothing.
    s.lsp.opened("notes.txt", "plaintext", "bad");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(s.starts.load(Ordering::SeqCst), 1);
    assert!(s.lsp.problems("notes.txt").is_empty());
    s.lsp.stop_all();
    assert!(!s.lsp.serves("src/main.rs"));
}

#[test]
fn restricted_starts_nothing_and_asks_once() {
    let s = setup();
    s.lsp.opened("src/main.rs", "rust", MAIN);
    s.lsp.answer_trust(false).unwrap();
    s.lsp.opened("src/other.rs", "rust", OTHER);
    assert_eq!(s.lsp.trust_question(), None, "asked once per window");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(s.starts.load(Ordering::SeqCst), 0);
    assert!(!s.cfg.path().join("trust.toml").exists());
    let none = ask(|done| s.lsp.completion("src/main.rs", 10, None, done));
    assert!(none.items.is_empty());
}

#[test]
fn edits_are_sent_and_problems_follow_them() {
    let s = running();
    // Type "xx" before "bad": the problem moves at once, then the
    // server's new report agrees.
    let at = MAIN.find("bad").unwrap();
    let after = format!("{}xx{}", &MAIN[..at], &MAIN[at..]);
    s.lsp.changed(
        "src/main.rs",
        &[Splice {
            from: at,
            to: at,
            insert: "xx".into(),
        }],
        &after,
    );
    let p = &s.lsp.problems("src/main.rs")[0];
    assert_eq!(&after[p.from..p.to], "bad", "moved with the text");
    // Remove it: the server reports none.
    let fixed = after.replace("xxbad", "good");
    let from = after.find("xxbad").unwrap();
    s.lsp.changed(
        "src/main.rs",
        &[Splice {
            from,
            to: from + 5,
            insert: "good".into(),
        }],
        &fixed,
    );
    wait_for("no problems", || s.lsp.problems("src/main.rs").is_empty());
    assert!(s.lsp.all_problems().is_empty());
}

#[test]
fn completion_offers_snippets_edits_and_resolves_imports() {
    let s = running();
    let at = MAIN.find("helper").unwrap() + 3; // "hel|per"
    let list = ask(|done| s.lsp.completion("src/main.rs", at, None, done));
    assert_eq!(list.at, at);
    let by = |l: &str| list.items.iter().find(|i| i.label == l).cloned().unwrap();
    let println = by("println!");
    assert!(println.snippet);
    assert_eq!(println.insert, "println!(\"${1:text}\")$0");
    assert_eq!(
        println.from,
        MAIN.find("helper").unwrap(),
        "the word typed so far"
    );
    assert_eq!(println.kind, Some("fn"));
    let print = by("print");
    assert_eq!(
        (print.from, print.tail, print.insert.as_str()),
        (at - 3, 0, "print")
    );
    let fmt = by("fmt_all");
    assert!(fmt.resolvable());
    let fmt = ask(|done| s.lsp.resolve("src/main.rs", fmt, done));
    assert_eq!(
        fmt.extra,
        vec![TextChange {
            from: 0,
            to: 0,
            text: "use fmt::all;\n".into()
        }]
    );
    assert_eq!(fmt.doc.as_deref(), Some("Formats **all**."));
}

#[test]
fn hover_definition_and_references() {
    let s = running();
    let at = MAIN.find("helper").unwrap() + 1;
    let h = ask(|done| s.lsp.hover("src/main.rs", at, done)).unwrap();
    assert!(h.markdown.contains("fn helper()"));
    let defs = ask(|done| s.lsp.definition("src/main.rs", at, done));
    assert_eq!(defs.len(), 1);
    assert_eq!(
        defs[0].path.as_deref(),
        Some("src/main.rs"),
        "the first occurrence"
    );
    assert_eq!((defs[0].line, defs[0].column), (3, 5));
    let (files, outside) = ask(|done| {
        s.lsp
            .references("src/main.rs", at, move |f, o| done((f, o)))
    });
    assert_eq!(outside, 0);
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/main.rs", "src/other.rs"]);
    let other = &files[1].lines;
    assert_eq!(other.len(), 2);
    assert_eq!(other[0].text, "use crate::helper;");
    let (a, b) = other[0].ranges[0];
    assert_eq!(&other[0].text[a..b], "helper");
}

#[test]
fn a_rename_is_planned_as_reviewed_file_changes() {
    let s = running();
    let at = MAIN.find("helper").unwrap();
    let edits = ask(|done| s.lsp.rename("src/main.rs", at, "assist", done)).unwrap();
    assert_eq!(edits.len(), 2);
    let changes = s.app.plan_edits(&edits).unwrap();
    assert_eq!(changes[0].text, MAIN.replace("helper", "assist"));
    assert_eq!(changes[1].count, 2);
    let done = s.app.replace_in_files(&changes);
    assert_eq!(done.written.len(), 2);
    let on_disk = std::fs::read_to_string(s.dir.path().join("src/other.rs")).unwrap();
    assert_eq!(on_disk, OTHER.replace("helper", "assist"));
    // Planned on text that is no longer on disk: refused.
    assert!(s.app.plan_edits(&edits).is_err());
}

#[test]
fn formatting_and_code_actions() {
    let s = running();
    let fmt = ask(|done| s.lsp.format("src/other.rs", 4, true, done)).unwrap();
    assert_eq!(apply(OTHER, &fmt), "use crate::helper;\n\nfn helper() {}\n");
    let at = MAIN.find("bad").unwrap();
    let actions = ask(|done| s.lsp.actions("src/main.rs", at, at, done));
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Replace with good");
    assert!(actions[0].preferred);
    let edits = ask(|done| s.lsp.run_action("src/main.rs", actions[0].clone(), done)).unwrap();
    let changes = s.app.plan_edits(&edits).unwrap();
    assert_eq!(changes[0].text, MAIN.replace("bad", "good"));
}

#[test]
fn settings_choose_or_turn_off_a_server() {
    let s = setup();
    std::fs::write(
        s.cfg.path().join(crate::code::FILE),
        "[servers.rust]\ndisabled = true\n",
    )
    .unwrap();
    s.lsp.reload_settings();
    s.lsp.opened("src/main.rs", "rust", MAIN);
    assert_eq!(s.lsp.trust_question(), None, "no server: nothing to ask");
}
