//! The agent against a local mock of `/v1/messages` that replays SSE
//! fixtures shaped like the documented stream. No network, no key. The
//! approval tests also drive a real `relate` (skipped without it).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use monk_agent::{
    Agent, Approver, Client, Credentials, Decision, Display, Ending, Events, Proposal, Tools,
};
use monk_core::AgentConfig;
use monk_graph::{Relate, index_vault};
use monk_vault::Vault;
use serde_json::{Value, json};

/// One canned HTTP response.
struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
}

fn ok(events: &[Value]) -> Reply {
    Reply {
        status: 200,
        headers: vec![("content-type", "text/event-stream".into())],
        body: events
            .iter()
            .map(|e| format!("event: {}\ndata: {}\n\n", e["type"].as_str().unwrap(), e))
            .collect(),
    }
}

/// Requests seen: `(headers lower-cased, JSON body)`.
type Seen = Arc<Mutex<Vec<(Vec<(String, String)>, Value)>>>;

fn serve(replies: Vec<Reply>) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Arc::default();
    let log = seen.clone();
    let mut queue: VecDeque<Reply> = replies.into();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            // The request line, as `:line` (`GET /v1/models?limit=1000 HTTP/1.1`).
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            let mut headers = vec![(":line".to_owned(), first.trim_end().to_owned())];
            let mut len = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    let (k, v) = (k.trim().to_lowercase(), v.trim().to_owned());
                    if k == "content-length" {
                        len = v.parse().unwrap();
                    }
                    headers.push((k, v));
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            log.lock().unwrap().push((
                headers,
                serde_json::from_slice(&body).unwrap_or(Value::Null),
            ));
            let Some(r) = queue.pop_front() else { break };
            let mut out = format!(
                "HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n",
                r.status,
                r.body.len()
            );
            for (k, v) in &r.headers {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str("\r\n");
            out.push_str(&r.body);
            let _ = stream.write_all(out.as_bytes());
        }
    });
    (url, seen)
}

fn start(id: &str) -> Value {
    json!({"type":"message_start","message":{"id":id,"type":"message","role":"assistant","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":20,"cache_read_input_tokens":0}}})
}
fn block(i: usize, b: Value) -> Value {
    json!({"type":"content_block_start","index":i,"content_block":b})
}
fn delta(i: usize, d: Value) -> Value {
    json!({"type":"content_block_delta","index":i,"delta":d})
}
fn stop(i: usize) -> Value {
    json!({"type":"content_block_stop","index":i})
}
fn end(reason: &str) -> Vec<Value> {
    vec![
        json!({"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null},"usage":{"output_tokens":9}}),
        json!({"type":"message_stop"}),
    ]
}
fn text_reply(text: &str) -> Reply {
    let mut e = vec![
        start("msg_t"),
        block(0, json!({"type":"thinking","thinking":""})),
        delta(0, json!({"type":"thinking_delta","thinking":"Answering."})),
        delta(0, json!({"type":"signature_delta","signature":"sig-t"})),
        stop(0),
        block(1, json!({"type":"text","text":""})),
    ];
    for chunk in text.split_inclusive(' ') {
        e.push(delta(1, json!({"type":"text_delta","text":chunk})));
    }
    e.push(stop(1));
    e.extend(end("end_turn"));
    ok(&e)
}
fn tool_reply(id: &str, name: &str, input: &str) -> Reply {
    let (a, b) = input.split_at(input.len() / 2);
    let mut e = vec![
        start("msg_u"),
        block(0, json!({"type":"thinking","thinking":""})),
        delta(0, json!({"type":"thinking_delta","thinking":"Use a tool."})),
        delta(0, json!({"type":"signature_delta","signature":"sig-u"})),
        stop(0),
        block(1, json!({"type":"tool_use","id":id,"name":name,"input":{}})),
        delta(1, json!({"type":"input_json_delta","partial_json":a})),
        delta(1, json!({"type":"input_json_delta","partial_json":b})),
        stop(1),
    ];
    e.extend(end("tool_use"));
    ok(&e)
}

#[derive(Default)]
struct Screen {
    text: String,
    tools: Vec<String>,
}
impl Events for Screen {
    fn text(&mut self, t: &str) {
        self.text.push_str(t);
    }
}
impl Display for Screen {
    fn tool(&mut self, name: &str, _: &Value) {
        self.tools.push(name.to_owned());
    }
}

struct Scripted(Vec<Decision>, Arc<Mutex<Vec<String>>>);
impl Approver for Scripted {
    fn decide(&mut self, p: &Proposal) -> Decision {
        self.1
            .lock()
            .unwrap()
            .push(format!("{} {}", p.tool(), p.target()));
        self.0.remove(0)
    }
}

fn vault(dir: &Path) -> Vault {
    let root = dir.join("vault");
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::create_dir_all(root.join("Books")).unwrap();
    fs::write(
        root.join("Books/Dune.md"),
        "# Dune\nBy [[Frank Herbert]].\nStatus: reading\n",
    )
    .unwrap();
    fs::write(root.join("Frank Herbert.md"), "# Frank Herbert\nAuthor.\n").unwrap();
    Vault::open(root).unwrap()
}

fn agent(url: &str, dir: &Path, decisions: Vec<Decision>, asked: Arc<Mutex<Vec<String>>>) -> Agent {
    agent_with(
        url,
        dir,
        Credentials::ApiKey("sk-test".into()),
        AgentConfig::default(),
        Box::new(Scripted(decisions, asked)),
    )
}

fn agent_with(
    url: &str,
    dir: &Path,
    creds: Credentials,
    cfg: AgentConfig,
    approver: Box<dyn Approver>,
) -> Agent {
    let v = vault(dir);
    let graph = Relate::new("relate", v.root().join(".monk/graph"));
    let client = Client::new(creds, Some(url.to_owned()))
        .unwrap()
        .with_retries(3, Duration::from_millis(1));
    let tools = Tools::new(Vault::open(v.root()).unwrap(), graph.clone(), 10, 50, None);
    Agent::new(client, cfg, tools, graph, approver)
}

fn json_reply(status: u16, body: Value) -> Reply {
    Reply {
        status,
        headers: vec![("content-type", "application/json".into())],
        body: body.to_string(),
    }
}

fn relate_available() -> bool {
    let ok = std::process::Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("skipping: `relate` not on PATH (install from https://relatedb.ai)");
    }
    ok
}

#[test]
fn streams_text_with_the_documented_request_shape() {
    if !relate_available() {
        return; // sessions are written to the graph
    }
    let (url, seen) = serve(vec![text_reply("Dune is by [[Frank Herbert]].")]);
    let dir = tempfile::tempdir().unwrap();
    let mut a = agent(&url, dir.path(), vec![], Arc::default());
    let mut s = a.start("Who wrote Dune?").unwrap();
    let mut screen = Screen::default();
    let turn = a.ask(&mut s, "Who wrote Dune?", &mut screen).unwrap();
    assert_eq!(turn.ending, Ending::Answered);
    assert_eq!(turn.text, "Dune is by [[Frank Herbert]].");
    assert_eq!(screen.text, turn.text);

    let (headers, body) = seen.lock().unwrap()[0].clone();
    let h = |k: &str| {
        headers
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(h("x-api-key"), Some("sk-test"));
    assert_eq!(h("anthropic-version"), Some("2026-10-21"));
    assert_eq!(h("anthropic-beta"), Some("server-side-fallback-2026-07-01"));
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["stream"], true);
    assert_eq!(
        body["thinking"],
        json!({"type": "adaptive", "display": "summarized"})
    );
    assert_eq!(body["output_config"], json!({"effort": "high"}));
    assert_eq!(body["tool_choice"], json!({"type": "auto"}));
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(
        body["system"][0]["cache_control"],
        json!({"type": "ephemeral"})
    );
    assert!(body.get("temperature").is_none() && body["thinking"].get("budget_tokens").is_none());
    for t in body["tools"].as_array().unwrap() {
        assert_eq!(t["strict"], true, "{}", t["name"]);
        assert_eq!(t["input_schema"]["additionalProperties"], false);
        let props: Vec<&String> = t["input_schema"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        let req: Vec<&str> = t["input_schema"]["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect();
        assert_eq!(
            props.len(),
            req.len(),
            "every property is required in {}",
            t["name"]
        );
    }
    // The transcript holds the session header, the question and the answer.
    let log = fs::read_to_string(s.path()).unwrap();
    assert_eq!(log.lines().count(), 3);
    assert!(!log.contains("sk-test"));
}

#[test]
fn a_local_server_gets_only_the_common_fields() {
    if !relate_available() {
        return;
    }
    let (url, seen) = serve(vec![
        tool_reply("toolu_1", "read_note", r#"{"note": "Dune"}"#),
        text_reply("Dune is by [[Frank Herbert]]."),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let cfg = AgentConfig {
        provider: "local".into(),
        model: "qwen3-8b".into(),
        ..AgentConfig::default()
    };
    let mut a = agent_with(
        &url,
        dir.path(),
        Credentials::None,
        cfg,
        Box::new(Scripted(vec![], Arc::default())),
    );
    let mut s = a.start("Who wrote Dune?").unwrap();
    let turn = a
        .ask(&mut s, "Who wrote Dune?", &mut Screen::default())
        .unwrap();
    assert_eq!(turn.ending, Ending::Answered);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "the tool round trip works the same way");
    for (headers, body) in &seen {
        let names: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
        assert!(!names.contains(&"x-api-key") && !names.contains(&"authorization"));
        assert!(!names.contains(&"anthropic-beta"));
        assert_eq!(body["model"], "qwen3-8b");
        assert_eq!(body["stream"], true);
        assert!(body["system"].is_string());
        for k in [
            "thinking",
            "output_config",
            "fallbacks",
            "cache_control",
            "tool_choice",
        ] {
            assert!(body.get(k).is_none(), "{k} sent to a local server");
        }
        for t in body["tools"].as_array().unwrap() {
            assert!(t.get("strict").is_none() && t.get("eager_input_streaming").is_none());
            assert!(t["input_schema"].is_object());
        }
    }
}

#[test]
fn models_are_listed_page_by_page() {
    let (url, seen) = serve(vec![
        json_reply(
            200,
            json!({"data": [{"id": "claude-opus-5-5", "display_name": "Claude Opus 5.5"}], "has_more": true, "last_id": "claude-opus-5-5"}),
        ),
        // LM Studio's and Ollama's shape: no paging, no display names.
        json_reply(
            200,
            json!({"object": "list", "data": [{"id": "qwen3-8b", "object": "model"}]}),
        ),
        json_reply(
            401,
            json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}),
        ),
    ]);
    let client = Client::new(Credentials::ApiKey("sk-test".into()), Some(url)).unwrap();
    let models = client.models().unwrap();
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["claude-opus-5-5", "qwen3-8b"]);
    assert_eq!(models[0].display_name.as_deref(), Some("Claude Opus 5.5"));
    assert_eq!(models[1].display_name, None);
    let lines: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|(h, _)| h[0].1.clone())
        .collect();
    assert!(
        lines[0].starts_with("GET /v1/models?limit=1000 "),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].contains("after_id=claude-opus-5-5"),
        "{}",
        lines[1]
    );
    let e = client.models().unwrap_err();
    assert!(e.to_string().contains("401"), "{e}");
}

#[test]
fn tool_round_trip_echoes_thinking_and_answers_errors() {
    if !relate_available() {
        return;
    }
    let (url, seen) = serve(vec![
        tool_reply("toolu_1", "read_note", r#"{"note": "Dune"}"#),
        tool_reply("toolu_2", "read_note", r#"{"note": "Dune"#), // invalid JSON
        tool_reply(
            "toolu_3",
            "graph_query",
            r#"{"cypher": "CREATE (:Oops)", "params_json": "{}"}"#,
        ),
        text_reply("Done."),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let mut a = agent(&url, dir.path(), vec![], Arc::default());
    let v = Vault::open(dir.path().join("vault")).unwrap();
    index_vault(&v, &Relate::new("relate", v.root().join(".monk/graph")), 0).unwrap();
    let mut s = a.start("t").unwrap();
    let mut screen = Screen::default();
    let turn = a.ask(&mut s, "Read Dune", &mut screen).unwrap();
    assert_eq!(turn.text, "Done.");
    assert_eq!(screen.tools, ["read_note", "graph_query"]);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    let second = &seen[1].1["messages"];
    // The assistant turn goes back unchanged, thinking signature included.
    assert_eq!(
        second[1]["content"][0],
        json!({"type":"thinking","thinking":"Use a tool.","signature":"sig-u"})
    );
    let r = &second[2]["content"][0];
    assert_eq!(r["tool_use_id"], "toolu_1");
    assert!(
        r["content"]
            .as_str()
            .unwrap()
            .contains("By [[Frank Herbert]]."),
        "{r}"
    );
    let bad = &seen[2].1["messages"][4]["content"][0];
    assert_eq!(bad["is_error"], true);
    assert!(bad["content"].as_str().unwrap().contains("INVALID_JSON"));
    let write = &seen[3].1["messages"][6]["content"][0];
    assert_eq!(write["is_error"], true, "graph_query is read-only: {write}");
}

#[test]
fn data_questions_check_the_schema_then_run_a_view() {
    if !relate_available() {
        return;
    }
    let (url, seen) = serve(vec![
        tool_reply("toolu_1", "vault_schema", "{}"),
        tool_reply(
            "toolu_2",
            "run_view",
            r#"{"kind": "chart", "yaml": "filters: file.inFolder(\"Books\")\nchart: stat\ny: count\n", "note": ""}"#,
        ),
        tool_reply(
            "toolu_3",
            "run_view",
            r#"{"kind": "base", "yaml": "filters: nope(", "note": ""}"#,
        ),
        text_reply("One book. ```chart\nchart: stat\n```"),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let mut a = agent(&url, dir.path(), vec![], Arc::default());
    let v = Vault::open(dir.path().join("vault")).unwrap();
    index_vault(&v, &Relate::new("relate", v.root().join(".monk/graph")), 0).unwrap();
    let mut s = a.start("t").unwrap();
    let mut screen = Screen::default();
    a.ask(&mut s, "How many books?", &mut screen).unwrap();
    assert_eq!(screen.tools, ["vault_schema", "run_view", "run_view"]);
    let seen = seen.lock().unwrap();
    let names: Vec<&str> = seen[0].1["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"vault_schema") && names.contains(&"run_view"));
    let schema = seen[1].1["messages"][2]["content"][0]["content"]
        .as_str()
        .unwrap();
    assert!(schema.contains("2 note(s)"), "{schema}");
    assert!(schema.contains("Books 1"), "{schema}");
    let run = &seen[2].1["messages"][4]["content"][0];
    assert_ne!(run["is_error"], true, "{run}");
    let run = run["content"].as_str().unwrap();
    assert!(run.contains("1 row(s) match"), "{run}");
    assert!(run.contains("chart stat"), "{run}");
    let bad = &seen[3].1["messages"][6]["content"][0];
    assert_eq!(bad["is_error"], true);
    assert!(
        bad["content"].as_str().unwrap().contains("does not run"),
        "{bad}"
    );
}

#[test]
fn refusal_drops_the_turn_and_runs_no_tools() {
    if !relate_available() {
        return;
    }
    let mut e = vec![
        start("msg_r"),
        block(
            0,
            json!({"type":"tool_use","id":"toolu_x","name":"create_note","input":{}}),
        ),
        delta(
            0,
            json!({"type":"input_json_delta","partial_json":"{\"path\": \"X.md\""}),
        ),
        json!({"type":"message_delta","delta":{"stop_reason":"refusal","stop_details":{"type":"refusal","category":"cyber","explanation":null}},"usage":{"output_tokens":1}}),
        json!({"type":"message_stop"}),
    ];
    e.insert(4, stop(0));
    let (url, _) = serve(vec![ok(&e), text_reply("Hi.")]);
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::<Mutex<Vec<String>>>::default();
    let mut a = agent(&url, dir.path(), vec![], asked.clone());
    let mut s = a.start("t").unwrap();
    let turn = a
        .ask(&mut s, "do something", &mut Screen::default())
        .unwrap();
    assert_eq!(
        turn.ending,
        Ending::Refused {
            category: Some("cyber".into())
        }
    );
    assert!(s.messages.is_empty());
    assert!(asked.lock().unwrap().is_empty());
    assert!(!dir.path().join("vault/X.md").exists());
    // The session goes on.
    assert_eq!(
        a.ask(&mut s, "hello", &mut Screen::default()).unwrap().text,
        "Hi."
    );
}

#[test]
fn retries_429_and_overload_then_fails_on_bad_streams() {
    if !relate_available() {
        return;
    }
    let busy = Reply {
        status: 429,
        headers: vec![
            ("retry-after", "0".into()),
            ("content-type", "application/json".into()),
        ],
        body: r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#
            .into(),
    };
    let overloaded = ok(&[
        start("m"),
        json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}),
    ]);
    let malformed = Reply {
        status: 200,
        headers: vec![("content-type", "text/event-stream".into())],
        body: "event: message_start\ndata: {\"type\": \"message_start\", oops\n\n".into(),
    };
    let (url, seen) = serve(vec![busy, overloaded, text_reply("Fine."), malformed]);
    let dir = tempfile::tempdir().unwrap();
    let mut a = agent(&url, dir.path(), vec![], Arc::default());
    let mut s = a.start("t").unwrap();
    assert_eq!(
        a.ask(&mut s, "q", &mut Screen::default()).unwrap().text,
        "Fine."
    );
    assert_eq!(seen.lock().unwrap().len(), 3);
    let e = a.ask(&mut s, "again", &mut Screen::default()).unwrap_err();
    assert!(e.to_string().contains("not JSON"), "{e}");
    let bad_request = Reply {
        status: 400,
        headers: vec![],
        body: r#"{"type":"error","error":{"type":"invalid_request_error","message":"nope"}}"#
            .into(),
    };
    let (url, seen) = serve(vec![bad_request]);
    let mut b = agent(
        &url,
        tempfile::tempdir().unwrap().path(),
        vec![],
        Arc::default(),
    );
    let mut s = b.start("t").unwrap();
    let e = b.ask(&mut s, "q", &mut Screen::default()).unwrap_err();
    assert!(e.to_string().contains("400 invalid_request_error"), "{e}");
    assert_eq!(seen.lock().unwrap().len(), 1, "a 400 is not retried");
}

fn hash(p: &Path) -> String {
    blake3::hash(&fs::read(p).unwrap()).to_hex().to_string()
}

#[test]
fn nothing_is_written_without_an_approval_record() {
    if !relate_available() {
        return;
    }
    let diff = "@@ -3,1 +3,1 @@\n-Status: reading\n+Status: finished\n";
    let edit = serde_json::to_string(
        &json!({"note": "Dune", "diff": diff, "reason": "You said you finished it."}),
    )
    .unwrap();
    let create = serde_json::to_string(
        &json!({"path": "Ideas/Spice.md", "content": "# Spice\n", "reason": "r"}),
    )
    .unwrap();
    let remember = serde_json::to_string(&json!({
        "entities": [{"kind": "person", "name": "Frank Herbert", "notes": ["Books/Dune"]}],
        "observations": [{"text": "Wrote Dune.", "about": ["Frank Herbert"], "notes": ["Dune"]}],
    }))
    .unwrap();
    let (url, _) = serve(vec![
        tool_reply("t1", "propose_edit", &edit),
        tool_reply("t2", "create_note", &create),
        tool_reply("t3", "propose_edit", &edit),
        tool_reply("t4", "remember", &remember),
        text_reply("Ok."),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::<Mutex<Vec<String>>>::default();
    let decisions = vec![
        Decision::Reject("not yet".into()),
        Decision::Reject(String::new()),
        Decision::Approve,
        Decision::Approve,
    ];
    let mut a = agent(&url, dir.path(), decisions, asked.clone());
    let root = dir.path().join("vault");
    let dune = root.join("Books/Dune.md");
    let before = hash(&dune);
    let mut s = a.start("t").unwrap();
    let turn = a.ask(&mut s, "update", &mut Screen::default()).unwrap();
    assert_eq!(turn.text, "Ok.");
    assert_eq!(
        *asked.lock().unwrap(),
        [
            "propose_edit Books/Dune.md",
            "create_note Ideas/Spice.md",
            "propose_edit Books/Dune.md",
            "remember working memory"
        ]
    );
    assert_ne!(hash(&dune), before);
    assert!(
        fs::read_to_string(&dune)
            .unwrap()
            .contains("Status: finished")
    );
    assert!(
        !root.join("Ideas/Spice.md").exists(),
        "rejected create wrote nothing"
    );
    let log = fs::read_to_string(root.join(".monk/agent/approvals.jsonl")).unwrap();
    let rows: Vec<Value> = log
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let decisions: Vec<&str> = rows
        .iter()
        .map(|r| r["decision"].as_str().unwrap())
        .collect();
    assert_eq!(decisions, ["rejected", "rejected", "approved", "approved"]);
    assert_eq!(rows[0]["reason"], "not yet");
    assert_eq!(rows[2]["base_hash"], before);
    // The replaced version is in the note's history.
    assert!(
        Vault::open(&root)
            .unwrap()
            .history()
            .latest("Books/Dune.md")
            .unwrap()
            .is_some()
    );
    let g = Relate::new("relate", root.join(".monk/graph")).read_only();
    let n = g
        .query("MATCH (:Note {id: 'Books/Dune'})-[:MENTIONS]->(e:Entity)<-[:ABOUT]-(o:Observation)-[:FROM]->(:Session) RETURN e.key AS k, o.text AS t", &monk_graph::params! {})
        .unwrap();
    assert_eq!(n.len(), 1);
    assert_eq!(n[0]["k"], "person:frank herbert");
}

#[test]
fn a_failed_request_mid_turn_leaves_the_session_usable() {
    if !relate_available() {
        return;
    }
    let bad_request = Reply {
        status: 400,
        headers: vec![],
        body: r#"{"type":"error","error":{"type":"invalid_request_error","message":"nope"}}"#
            .into(),
    };
    let (url, seen) = serve(vec![
        tool_reply("toolu_1", "read_note", r#"{"note": "Dune"}"#),
        bad_request,
        text_reply("Hi."),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let mut a = agent(&url, dir.path(), vec![], Arc::default());
    let mut s = a.start("t").unwrap();
    assert!(a.ask(&mut s, "Read Dune", &mut Screen::default()).is_err());
    assert!(s.messages.is_empty(), "the failed turn is dropped whole");
    let turn = a.ask(&mut s, "hello", &mut Screen::default()).unwrap();
    assert_eq!(turn.text, "Hi.");
    // No unanswered tool_use goes back to the API.
    let third = &seen.lock().unwrap()[2].1["messages"];
    assert_eq!(third.as_array().unwrap().len(), 1, "{third}");
    assert_eq!(third[0]["role"], "user");
    assert!(third[0].to_string().contains("hello"), "{third}");
}

#[test]
fn calls_made_before_a_fallback_never_run() {
    if !relate_available() {
        return;
    }
    let mut e = vec![
        start("msg_f"),
        block(
            0,
            json!({"type":"tool_use","id":"toolu_x","name":"create_note","input":{}}),
        ),
        delta(
            0,
            json!({"type":"input_json_delta","partial_json":"{\"path\": \"X.md\", \"content\": \"x\", \"reason\": \"r\"}"}),
        ),
        stop(0),
        block(
            1,
            json!({"type":"fallback","from":{"model":"claude-opus-5-5"},"to":{"model":"claude-opus-5"}}),
        ),
        stop(1),
        block(2, json!({"type":"text","text":""})),
        delta(2, json!({"type":"text_delta","text":"I can't do that."})),
        stop(2),
    ];
    e.extend(end("end_turn"));
    let (url, seen) = serve(vec![ok(&e), text_reply("Hi.")]);
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::<Mutex<Vec<String>>>::default();
    let mut a = agent(&url, dir.path(), vec![Decision::Approve], asked.clone());
    let mut s = a.start("t").unwrap();
    let mut screen = Screen::default();
    let turn = a.ask(&mut s, "make X", &mut screen).unwrap();
    assert_eq!(turn.ending, Ending::Answered);
    assert!(screen.tools.is_empty());
    assert!(asked.lock().unwrap().is_empty());
    assert!(!dir.path().join("vault/X.md").exists());
    a.ask(&mut s, "hello", &mut Screen::default()).unwrap();
    let sent = &seen.lock().unwrap()[1].1["messages"][1]["content"];
    assert!(
        sent.as_array()
            .unwrap()
            .iter()
            .all(|b| b["type"] != "tool_use"),
        "{sent}"
    );
}

#[test]
fn the_eval_harness_scores_each_answer() {
    if !relate_available() {
        return;
    }
    use monk_agent::eval::{self, EvalSet};
    let set = EvalSet::parse(
        r#"{"cases": [
            {"id": "a", "question": "Who wrote Dune?", "cite": ["Books/Dune.md"], "mention": ["Frank Herbert"]},
            {"id": "b", "question": "Status of Dune?", "cite": ["Books/Dune.md"], "mention": ["reading"]}
        ]}"#,
    )
    .unwrap();
    let (url, seen) = serve(vec![
        text_reply("Frank Herbert wrote it ([[Dune]])."),
        text_reply("No idea."),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let mut a = agent(&url, dir.path(), vec![], Arc::default());
    let notes = Vault::open(dir.path().join("vault"))
        .unwrap()
        .scan()
        .unwrap()
        .notes;
    let mut heard = Vec::new();
    let scores = eval::run(&mut a, &set, None, &notes, &mut |c, answer, _| {
        heard.push((c.id.clone(), answer.to_owned()))
    })
    .unwrap();
    assert_eq!(heard[1], ("b".into(), "No idea.".into()));
    assert_eq!(
        scores.iter().map(|s| s.passed).collect::<Vec<_>>(),
        [true, false]
    );
    // Each case starts fresh: the second request carries one question.
    let second = &seen.lock().unwrap()[1].1["messages"];
    assert_eq!(second.as_array().unwrap().len(), 1, "{second}");
}
