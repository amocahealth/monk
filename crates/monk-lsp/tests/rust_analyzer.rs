//! The client against the real rust-analyzer, when it is on `PATH`
//! (skipped otherwise): a syntax error is reported, hover answers, and the
//! server stops with its process group.

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use monk_lsp::types::{HoverParams, Position, TextDocumentIdentifier, TextDocumentPositionParams};
use monk_lsp::{Client, Event, LineIndex, Spec, servers, uri};
use serde_json::json;

#[test]
fn rust_analyzer_reports_a_syntax_error_and_answers_hover() {
    let path = std::env::var_os("PATH");
    let Some(program) = servers::find_program("rust-analyzer", path.as_ref()) else {
        eprintln!("skipped: rust-analyzer is not on PATH");
        return;
    };
    // The rustup proxy is on PATH even without the component.
    let works = std::process::Command::new(&program)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !works {
        eprintln!("skipped: rust-analyzer does not run here");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let text =
        "fn main() {\n    let answer: i32 = 42;\n    let _ = answer;\n    let broken = ;\n}\n";
    std::fs::write(root.join("src/main.rs"), text).unwrap();

    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let spec = Spec {
        name: "rust-analyzer".into(),
        program,
        args: vec![],
        // No `cargo check`: only rust-analyzer's own diagnostics.
        settings: json!({ "rust-analyzer": { "checkOnSave": false, "check": { "command": "check" } } }),
        init_section: Some("rust-analyzer".into()),
    };
    let client = Client::spawn(
        &spec,
        root,
        Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
        Duration::from_secs(30),
    )
    .expect("rust-analyzer starts");
    let file = root.join("src/main.rs");
    let u = uri::from_path(&file);
    client.did_open(&u, "rust", 1, text).unwrap();

    let until = Instant::now() + Duration::from_secs(90);
    let mut found = None;
    while Instant::now() < until && found.is_none() {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(Event::Diagnostics(d)) if d.uri == u => {
                found = d
                    .diagnostics
                    .into_iter()
                    .find(|d| d.message.contains("expected"));
            }
            _ => {}
        }
    }
    if found.is_none() {
        eprintln!("log: {:#?}", client.log());
    }
    let diag = found.expect("a syntax error reported in time");
    let index = LineIndex::new(text, client.encoding());
    let (a, b) = index.bytes(diag.range);
    assert!(a <= text.find("= ;").unwrap() + 2 && b >= a, "{a}..{b}");

    let at = index.position(text.find("answer").unwrap() + 2);
    let hover = client
        .request_wait::<monk_lsp::types::request::HoverRequest>(
            HoverParams {
                text_document_position_params: TextDocumentPositionParams {
                    text_document: TextDocumentIdentifier { uri: u.clone() },
                    position: Position::new(at.line, at.character),
                },
                work_done_progress_params: Default::default(),
            },
            Duration::from_secs(30),
        )
        .expect("hover answers")
        .expect("something to show");
    let shown = serde_json::to_string(&hover.contents).unwrap();
    assert!(shown.contains("i32"), "{shown}");

    let pid = client.pid().expect("a child process");
    client.stop(Duration::from_secs(5));
    assert!(!client.is_alive());
    assert!(!Path::new(&format!("/proc/{pid}")).exists() || cfg!(not(target_os = "linux")));
}
