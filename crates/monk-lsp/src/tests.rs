//! The client against the fake server (`fake.rs`) on a thread, over pipes:
//! initialize, incremental sync in both encodings, the server's own
//! requests, edits it asks for, a crash and a stop.

use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use lsp_types::{Position, Uri};
use serde_json::{Value, json};

use crate::pos::{Encoding, LineIndex, Splice};
use crate::{Client, Event, uri};

const WAIT: Duration = Duration::from_secs(5);

fn start(encoding: &'static str) -> (Client, mpsc::Receiver<Event>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let (client, handle) = crate::fake::start(
        encoding,
        Path::new("/tmp/project"),
        json!({ "fake": { "deep": { "on": true } } }),
        std::sync::Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
    )
    .unwrap();
    (client, rx, handle)
}

fn text_of(c: &Client, u: &Uri) -> String {
    let (tx, rx) = mpsc::channel();
    c.request_value("fake/text", json!({ "uri": u.as_str() }), move |r| {
        let _ = tx.send(r);
    });
    rx.recv_timeout(WAIT)
        .unwrap()
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

fn next_diagnostics(rx: &mpsc::Receiver<Event>) -> Vec<lsp_types::Diagnostic> {
    loop {
        match rx.recv_timeout(WAIT).expect("diagnostics") {
            Event::Diagnostics(d) => return d.diagnostics,
            _ => continue,
        }
    }
}

#[test]
fn incremental_sync_keeps_the_server_s_copy_equal_in_both_encodings() {
    for (asked, enc) in [("utf-8", Encoding::Utf8), ("utf-16", Encoding::Utf16)] {
        let (c, rx, _h) = start(asked);
        assert_eq!(c.encoding(), enc);
        let u: Uri = uri::from_path(Path::new("/tmp/project/a.rs"));
        let mut text = String::from("fn é😀() {}\nlet bad = 1;\n");
        c.did_open(&u, "rust", 1, &text).unwrap();
        let d = next_diagnostics(&rx);
        assert_eq!(d.len(), 1);
        let (a, b) = LineIndex::new(&text, enc).bytes(d[0].range);
        assert_eq!(&text[a..b], "bad", "a range in the agreed encoding");
        // Two cursors typing after the emoji and on line 2.
        let at1 = text.find("()").unwrap();
        let at2 = text.find("= 1").unwrap();
        let splices = vec![
            Splice {
                from: at1,
                to: at1,
                insert: "x".into(),
            },
            Splice {
                from: at2,
                to: at2 + 3,
                insert: "= \"bad\"\n// ü".into(),
            },
        ];
        let before = text.clone();
        for s in splices.iter().rev() {
            text.replace_range(s.from..s.to, &s.insert);
        }
        c.did_change(&u, 2, &before, &splices, &text).unwrap();
        assert_eq!(next_diagnostics(&rx).len(), 2);
        assert_eq!(text_of(&c, &u), text);
        c.stop(WAIT);
    }
}

#[test]
fn the_server_s_requests_are_answered_and_progress_reported() {
    let (c, rx, _h) = start("utf-16");
    let mut progress = Vec::new();
    while progress.len() < 3 {
        if let Event::Progress(p) = rx.recv_timeout(WAIT).unwrap() {
            progress.push(p);
        }
    }
    assert_eq!(progress[0].title, "Indexing");
    assert_eq!(progress[0].token, "7");
    assert_eq!(progress[1].percentage, Some(50));
    assert!(progress[2].done);
    let (tx, rx2) = mpsc::channel();
    c.request_value("fake/config", Value::Null, move |r| {
        let _ = tx.send(r);
    });
    let config = rx2.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(config, json!([{ "on": true }, null]), "dotted sections");
    c.stop(WAIT);
}

#[test]
fn edits_the_server_asks_for_are_answered_once() {
    let (c, rx, _h) = start("utf-16");
    for keep in [true, false] {
        let (tx, answer) = mpsc::channel();
        c.request_value("fake/applyEdit", json!({ "changes": {} }), move |r| {
            let _ = tx.send(r);
        });
        let reply = loop {
            if let Event::ApplyEdit { label, reply, .. } = rx.recv_timeout(WAIT).unwrap() {
                assert_eq!(label.as_deref(), Some("Fix"));
                break reply;
            }
        };
        if keep {
            reply.done(true, None);
        } else {
            drop(reply);
        }
        let got = answer.recv_timeout(WAIT).unwrap().unwrap();
        assert_eq!(got["applied"], json!(keep));
    }
    c.stop(WAIT);
}

#[test]
fn a_crash_fails_waiting_requests_and_is_reported() {
    let (c, rx, h) = start("utf-16");
    let (tx, answer) = mpsc::channel();
    c.request_value("fake/never", Value::Null, move |r| {
        let _ = tx.send(r);
    });
    c.notify_value("fake/crash", Value::Null).unwrap();
    h.join().unwrap();
    let got = answer.recv_timeout(WAIT).unwrap();
    assert!(matches!(got, Err(crate::Error::Exited)));
    loop {
        if let Event::Exited { .. } = rx.recv_timeout(WAIT).unwrap() {
            break;
        }
    }
    assert!(!c.is_alive());
    let late = c.request_wait::<lsp_types::request::HoverRequest>(
        lsp_types::HoverParams {
            text_document_position_params: lsp_types::TextDocumentPositionParams {
                text_document: lsp_types::TextDocumentIdentifier {
                    uri: uri::from_path(Path::new("/tmp/a")),
                },
                position: Position::new(0, 0),
            },
            work_done_progress_params: Default::default(),
        },
        WAIT,
    );
    assert!(matches!(late, Err(crate::Error::Exited)));
}

#[test]
fn stopping_says_shutdown_then_exit() {
    let (c, rx, h) = start("utf-16");
    c.stop(WAIT);
    h.join().expect("the fake server returned on exit");
    assert!(!c.is_alive());
    // A stop is not a crash.
    let exited = rx.try_iter().any(|e| matches!(e, Event::Exited { .. }));
    assert!(!exited);
}
