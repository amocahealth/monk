//! The app's agent worker against a local mock of `/v1/messages`: a
//! streamed answer, and a proposed note that is written only after the
//! panel approves it. Needs `relate` (the agent's tools read the graph);
//! skipped without it.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use monk_app::App;
use monk_app::chat::{Answer, ChatEvent, ChatLog, ChatSetup, Credentials};
use serde_json::{Value, json};

fn have_relate() -> bool {
    let ok = std::process::Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("skipping: `relate` not on PATH");
    }
    ok
}

/// Serve each body in turn as an SSE reply, then stop.
fn serve(bodies: Vec<String>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let mut queue: VecDeque<String> = bodies.into();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let line = line.trim_end().to_lowercase();
                if line.is_empty() {
                    break;
                }
                if let Some(v) = line.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let Some(reply) = queue.pop_front() else {
                break;
            };
            let out = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            let _ = stream.write_all(out.as_bytes());
        }
    });
    url
}

fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {}\n\n", e["type"].as_str().unwrap(), e))
        .collect()
}

fn reply(blocks: Vec<Vec<Value>>, stop: &str) -> String {
    let mut e = vec![
        json!({"type":"message_start","message":{"id":"m","type":"message","role":"assistant","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":5}}}),
    ];
    for b in blocks {
        e.extend(b);
    }
    e.push(
        json!({"type":"message_delta","delta":{"stop_reason":stop},"usage":{"output_tokens":3}}),
    );
    e.push(json!({"type":"message_stop"}));
    sse(&e)
}

fn text_block(i: usize, parts: &[&str]) -> Vec<Value> {
    let mut b = vec![
        json!({"type":"content_block_start","index":i,"content_block":{"type":"text","text":""}}),
    ];
    for p in parts {
        b.push(
            json!({"type":"content_block_delta","index":i,"delta":{"type":"text_delta","text":p}}),
        );
    }
    b.push(json!({"type":"content_block_stop","index":i}));
    b
}

fn tool_block(i: usize, name: &str, input: &Value) -> Vec<Value> {
    vec![
        json!({"type":"content_block_start","index":i,"content_block":{"type":"tool_use","id":"toolu_1","name":name,"input":{}}}),
        json!({"type":"content_block_delta","index":i,"delta":{"type":"input_json_delta","partial_json":input.to_string()}}),
        json!({"type":"content_block_stop","index":i}),
    ]
}

fn vault() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(
        root.join(".monk/config.toml"),
        "[graph]\nserve = false\n[embed]\nmodel = \"off\"\n",
    )
    .unwrap();
    fs::write(root.join("Dune.md"), "# Dune\nA desert planet.\n").unwrap();
    let app = App::open(root).unwrap();
    (dir, app)
}

/// Events until the question is finished.
fn until_done(rx: &mpsc::Receiver<ChatEvent>, log: &mut ChatLog, mut on: impl FnMut(&ChatEvent)) {
    loop {
        let e = rx.recv_timeout(Duration::from_secs(30)).expect("an event");
        on(&e);
        let done = matches!(e, ChatEvent::Answered { .. } | ChatEvent::Failed(_));
        log.apply(e);
        if done {
            return;
        }
    }
}

#[test]
fn the_panel_streams_answers_and_approves_writes() {
    if !have_relate() {
        return;
    }
    let (dir, app) = vault();
    let create = json!({"path": "Ideas/Spice.md", "content": "# Spice\nFrom [[Dune]].\n", "reason": "You asked for it."});
    let url = serve(vec![
        reply(
            vec![text_block(
                0,
                &["Dune is ", "a desert planet ", "([[Dune]])."],
            )],
            "end_turn",
        ),
        reply(vec![tool_block(0, "create_note", &create)], "tool_use"),
        reply(vec![text_block(0, &["Made it."])], "end_turn"),
    ]);
    let (tx, rx) = mpsc::channel();
    let chat = app.start_chat(
        ChatSetup {
            credentials: Some(Credentials::ApiKey("test-key".into())),
            base_url: Some(url),
        },
        move |e| {
            let _ = tx.send(e);
        },
    );
    let mut log = ChatLog::default();

    log.asked("What is Dune?");
    assert!(chat.ask("What is Dune?"));
    until_done(&rx, &mut log, |_| {});
    assert!(log.entries.iter().any(|e| matches!(e, monk_app::chat::Entry::Claude { text, .. } if text == "Dune is a desert planet ([[Dune]]).")), "{:?}", log.entries);

    log.asked("Make a note on spice.");
    assert!(chat.ask("Make a note on spice."));
    let spice = dir.path().join("Ideas/Spice.md");
    until_done(&rx, &mut log, |e| {
        if let ChatEvent::Proposal(p) = e {
            assert_eq!(
                (p.tool.as_str(), p.target.as_str()),
                ("create_note", "Ideas/Spice.md")
            );
            assert!(!spice.exists(), "nothing is written before the answer");
            assert!(chat.decide(p.id, Answer::Approve));
        }
    });
    assert!(
        fs::read_to_string(&spice)
            .unwrap()
            .contains("From [[Dune]].")
    );
    let approvals = fs::read_to_string(dir.path().join(".monk/agent/approvals.jsonl")).unwrap();
    assert!(
        approvals.contains("\"decision\":\"approved\""),
        "{approvals}"
    );
    assert!(!log.busy);
}

#[test]
fn without_credentials_the_panel_says_how_to_sign_in() {
    // Only meaningful where no key is set up for this process.
    if std::env::var_os("ANTHROPIC_API_KEY").is_some()
        || std::env::var_os("ANTHROPIC_AUTH_TOKEN").is_some()
    {
        return;
    }
    if !have_relate() {
        return;
    }
    let (_dir, app) = vault();
    let (tx, rx) = mpsc::channel();
    // An unreachable API: if `ant` has a login, the question fails there.
    let chat = app.start_chat(
        ChatSetup {
            credentials: None,
            base_url: Some("http://127.0.0.1:9".into()),
        },
        move |e| {
            let _ = tx.send(e);
        },
    );
    chat.ask("Hi");
    match rx.recv_timeout(Duration::from_secs(60)).unwrap() {
        ChatEvent::Failed(why) => assert!(!why.is_empty()),
        other => panic!("{other:?}"),
    }
}
