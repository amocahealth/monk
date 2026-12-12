//! Missions end to end against a mock of `/v1/messages` that answers by
//! role and task, and a real `relate` (skipped without it): plan, approve,
//! run in parallel in dependency order, a review that forces one revision,
//! the budget, resuming, one runner at a time, delivery as pending
//! proposals only, and the mission as a pack.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use monk_agent::{Client, Credentials};
use monk_core::Config;
use monk_graph::{Relate, params};
use monk_mission::mission::{self, NewMission};
use monk_mission::run::{self, Env, Progress, RunOptions};
use monk_mission::{Mission, MissionError, deliver, plan};
use serde_json::{Value, json};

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

// ---- The mock: one SSE reply per request, chosen from the request. ----

fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {}\n\n", e["type"].as_str().unwrap(), e))
        .collect()
}

fn start() -> Value {
    json!({"type":"message_start","message":{"id":"msg","type":"message","role":"assistant","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":20,"cache_read_input_tokens":0}}})
}

fn end(reason: &str) -> [Value; 2] {
    [
        json!({"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null},"usage":{"output_tokens":9}}),
        json!({"type":"message_stop"}),
    ]
}

fn text_reply(text: &str) -> String {
    let mut e = vec![
        start(),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}}),
        json!({"type":"content_block_stop","index":0}),
    ];
    e.extend(end("end_turn"));
    sse(&e)
}

fn tool_reply(name: &str, input: &Value) -> String {
    static ID: AtomicUsize = AtomicUsize::new(0);
    let id = format!("toolu_{}", ID.fetch_add(1, Ordering::Relaxed));
    let mut e = vec![
        start(),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":input.to_string()}}),
        json!({"type":"content_block_stop","index":0}),
    ];
    e.extend(end("tool_use"));
    sse(&e)
}

fn the_plan() -> Value {
    let t = |key: &str, kind: &str, deps: &[&str], order: i64, brief: &str| {
        json!({"key": key, "title": format!("Title {key}"), "kind": kind, "brief": brief,
               "depends_on": deps, "order": order})
    };
    json!({"tasks": [
        t("style", "groundwork", &[], 1, "The style guide."),
        t("cast", "groundwork", &[], 2, "The cast bible."),
        t("ch-1", "chapter", &["style", "cast"], 3, "Chapter one, after chapter:la-01. Mara Vell arrives."),
        t("ch-2", "chapter", &["ch-1"], 4, "Chapter two."),
        t("ch-3", "chapter", &["ch-1"], 5, "Chapter three."),
        t("ch-4", "chapter", &["ch-2", "ch-3"], 6, "Chapter four: Mara Vell again."),
    ]})
}

/// The reply to `body`: by the role in the system prompt, the task in the
/// first message, and how many turns the model has had.
fn route(body: &Value) -> String {
    let system = body["system"][0]["text"].as_str().unwrap_or_default();
    let role = system
        .split("Your role: ")
        .nth(1)
        .and_then(|s| s.split('.').next())
        .unwrap_or_default();
    let msgs = body["messages"].as_array().unwrap();
    let steps = msgs.iter().filter(|m| m["role"] == "assistant").count();
    let first = msgs[0]["content"][0]["text"].as_str().unwrap_or_default();
    let task = first
        .split("Task task:")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .map(|k| format!("task:{k}"))
        .unwrap_or_default();
    let submit = |title: &str| {
        tool_reply(
            "submit_artifact",
            &json!({"title": title, "body": format!("BODY<{task}>"), "summary": format!("SUMMARY<{task}>"),
                    "mentions": ["Mara Vell"]}),
        )
    };
    match (role, steps) {
        ("planner", 0) => tool_reply(
            "record_decisions",
            &json!({"decisions": ["Past tense, close third person on Mara."]}),
        ),
        ("planner", 1) => tool_reply("propose_tasks", &the_plan()),
        ("writer", 0) => tool_reply(
            "record_facts",
            &json!({"facts": [{"text": format!("FACT<{task}>"), "about": ["Mara Vell", "Nobody Known"]}]}),
        ),
        ("writer", 1) => submit(&format!("Piece {task}")),
        ("continuity", 0) if task == "task:ch-2/review-1" => tool_reply(
            "raise_issue",
            &json!({"text": "Mara cannot know the keeper's name yet.", "severity": "major", "quote": "Tobias"}),
        ),
        ("continuity", 0) => submit("Review"),
        ("continuity", 1) if task == "task:ch-2/review-1" => submit("Review"),
        _ => text_reply("Done."),
    }
}

type Seen = Arc<Mutex<Vec<Value>>>;

fn serve() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Arc::default();
    let log = seen.clone();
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
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-length")
                {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let reply = route(&body);
            log.lock().unwrap().push(body);
            let out = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            let _ = stream.write_all(out.as_bytes());
        }
    });
    (url, seen)
}

// ---- A vault, a mission and its environment. ----

fn vault(dir: &Path) -> PathBuf {
    let root = dir.join("vault");
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(
        root.join("Ideas.md"),
        "# Ideas\nA book about a lighthouse.\n",
    )
    .unwrap();
    root
}

fn env(root: &Path, url: &str) -> Env {
    let mut config = Config::default();
    config.agent.provider = "anthropic".into();
    config.mission.max_revisions = 1;
    let url = url.to_owned();
    Env {
        root: root.to_path_buf(),
        harness: Relate::new("relate", root.join(".monk/graph")),
        clients: Arc::new(move || {
            Ok(
                Client::new(Credentials::ApiKey("sk-test".into()), Some(url.clone()))?
                    .with_retries(2, Duration::from_millis(1)),
            )
        }),
        embedder: None,
        config,
    }
}

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/relate")
}

fn seeds(dir: &Path) -> Vec<PathBuf> {
    ["story-craft", "novel"]
        .iter()
        .map(|p| {
            let out = dir.join(format!("{p}.rl"));
            monk_graph::pack::build(Path::new("relate"), &examples().join(p), &out, false).unwrap();
            out
        })
        .collect()
}

fn new_mission(root: &Path, env: &Env, seeds: Vec<PathBuf>, budget: Option<u64>) -> Mission {
    mission::create(
        root,
        &env.config,
        &NewMission {
            template: "book".into(),
            goal: "A short novel about a lighthouse archive".into(),
            title: "The Lighthouse Archive".into(),
            brief: "Literary, 2,000 words a chapter.".into(),
            seeds,
            budget_tokens: budget,
            embed_dim: None,
        },
    )
    .unwrap()
}

fn tasks(m: &Mission) -> BTreeMap<String, plan::TaskRow> {
    plan::tasks(&m.reader())
        .unwrap()
        .into_iter()
        .map(|t| (t.key.clone(), t))
        .collect()
}

fn vault_files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == ".monk") {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.clone(), fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn quiet(_: &Progress) {}

#[test]
fn a_mission_runs_from_plan_to_pending_notes() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = vault(dir.path());
    let (url, seen) = serve();
    let env = env(&root, &url);
    let m = new_mission(&root, &env, seeds(dir.path()), None);
    assert_eq!(m.id, "the-lighthouse-archive");
    let before = vault_files(&root);

    // Gate 1: nothing runs before the plan is approved.
    let e = run::run(&env, &m, &RunOptions::default(), &quiet).unwrap_err();
    assert!(e.to_string().contains("approve the plan"), "{e}");
    let planned = run::plan(&env, &m, false).unwrap();
    assert_eq!(planned.tasks, 6);
    assert!(
        run::plan(&env, &m, false).is_err(),
        "a second plan needs --replan"
    );
    let e = run::run(&env, &m, &RunOptions::default(), &quiet).unwrap_err();
    assert!(e.to_string().contains("approve the plan"), "{e}");
    assert_eq!(plan::approve(&m).unwrap(), 6);

    let log = Mutex::new(Vec::new());
    let summary = run::run(
        &env,
        &m,
        &RunOptions {
            parallel: 3,
            ..RunOptions::default()
        },
        &|p: &Progress| log.lock().unwrap().push(p.clone()),
    )
    .unwrap();
    assert_eq!(summary.status, "done", "{summary:?}");
    // 6 planned, 4 chapter reviews, 1 revision from the major issue.
    assert_eq!((summary.started, summary.done, summary.failed), (11, 11, 0));
    // Writers: 3 calls each (7 runs); reviews: 2 calls, 3 for the one raising an issue.
    assert_eq!(summary.tokens, (7 * 3 + 3 * 2 + 3) * 29);

    let t = tasks(&m);
    assert_eq!(t.len(), 11);
    assert!(t.values().all(|t| t.status == "done"));
    assert!(t.contains_key("task:ch-2/rev-1") && !t.contains_key("task:ch-1/rev-1"));
    assert!(
        !t.contains_key("task:ch-2/review-2"),
        "max_revisions = 1: the revision is not reviewed again"
    );
    assert_eq!(t["task:ch-2/rev-1"].subject, "artifact:ch-2");

    // Dependency order, and each task started once.
    let events = m.events(1000).unwrap();
    let at = |event: &str, task: &str| {
        let found: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, e)| e["event"] == event && e["task"] == task)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(found.len(), 1, "{event} {task}: {found:?}");
        found[0]
    };
    assert!(at("done", "task:style") < at("started", "task:ch-1"));
    assert!(at("done", "task:ch-1/review-1") < at("started", "task:ch-2"));
    assert!(at("done", "task:ch-2/rev-1") < at("started", "task:ch-4"));
    assert!(at("done", "task:ch-3/review-1") < at("started", "task:ch-4"));
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|p| matches!(p, Progress::Added { stage, .. } if stage == "revision"))
    );

    // Memory: the issue is resolved by the revision; facts and mentions
    // link to the seeded character; the planner's decision is stored.
    let r = m.reader();
    let q = |c: &str| r.query(c, &params! {}).unwrap();
    let issues = q(
        "MATCH (t:Task)-[:RESOLVES]->(i:Issue {status: 'resolved'})-[:ON]->(a:Artifact) RETURN t.key AS t, a.key AS a",
    );
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0]["t"], "task:ch-2/rev-1");
    assert_eq!(q("MATCH (:Artifact {key: 'artifact:ch-2/rev-1'})-[:REVISES]->(:Artifact {key: 'artifact:ch-2'}) RETURN 1 AS x").len(), 1);
    assert_eq!(
        q("MATCH (f:Fact)-[:ABOUT]->(:Character {key: 'character:mara-vell'}) WHERE f.text STARTS WITH 'FACT<' RETURN f.key").len(),
        7,
        "every writer run recorded one fact about Mara"
    );
    assert_eq!(q("MATCH (:Artifact {key: 'artifact:ch-4'})-[:MENTIONS]->(:Entity {key: 'character:mara-vell'}) RETURN 1 AS x").len(), 1);
    assert_eq!(
        q("MATCH (d:Decision) RETURN d.text AS t")[0]["t"],
        "Past tense, close third person on Mara."
    );

    // Context: chapter four saw chapter two's revision in full, not the
    // first version, plus the decision, a seeded fact and its own role.
    let bodies = seen.lock().unwrap();
    let first_of = |task: &str| {
        bodies
            .iter()
            .find(|b| {
                b["messages"].as_array().unwrap().len() == 1
                    && b["messages"][0]["content"][0]["text"]
                        .as_str()
                        .unwrap()
                        .contains(&format!("Task {task} "))
            })
            .map(|b| {
                b["messages"][0]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .unwrap()
    };
    let ch4 = first_of("task:ch-4");
    assert!(
        ch4.contains("BODY<task:ch-2/rev-1>") && !ch4.contains("BODY<task:ch-2>"),
        "{ch4}"
    );
    assert!(ch4.contains("BODY<task:ch-3>"));
    assert!(ch4.contains("Past tense, close third person on Mara."));
    assert!(ch4.contains("<memory kind=\"entities\">") && ch4.contains("FACT<task:ch-1>"));
    let ch1 = first_of("task:ch-1");
    assert!(
        ch1.contains("<memory kind=\"seeds\">") && ch1.contains("chapter:la-01"),
        "{ch1}"
    );
    let rev = first_of("task:ch-2/rev-1");
    assert!(rev.contains("Mara cannot know the keeper's name yet."));
    // Roles get their own tools; none can write the vault.
    for b in bodies.iter() {
        let names: Vec<&str> = b["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        for w in ["create_note", "propose_edit", "create_report", "remember"] {
            assert!(!names.contains(&w), "{w} offered");
        }
    }
    let writer = bodies
        .iter()
        .find(|b| {
            b["system"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Your role: writer.")
        })
        .unwrap();
    let names: Vec<&str> = writer["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(
        names.contains(&"submit_artifact")
            && !names.contains(&"raise_issue")
            && !names.contains(&"propose_tasks")
    );
    drop(bodies);

    // Gate 2: delivery queues proposals; the vault is untouched.
    let delivered = deliver::deliver(&root, &m, None, false, false).unwrap();
    assert_eq!(
        delivered.iter().filter(|d| !d.pending.is_empty()).count(),
        6,
        "{delivered:?}"
    );
    let ch2 = delivered.iter().find(|d| d.task == "task:ch-2").unwrap();
    assert_eq!(ch2.artifact, "artifact:ch-2/rev-1");
    assert_eq!(ch2.path, "Books/The Lighthouse Archive/04 Title ch-2.md");
    let pending = monk_agent::pending::list(&root).unwrap();
    assert_eq!(pending.len(), 6);
    assert!(
        pending
            .iter()
            .all(|p| p.tool == "create_note" && p.client == "mission:the-lighthouse-archive")
    );
    let content = pending
        .iter()
        .find(|p| p.input["path"] == ch2.path)
        .unwrap()
        .input["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        content.starts_with("---\ntype: \"Chapter\"\n")
            && content.contains("BODY<task:ch-2/rev-1>")
    );
    assert_eq!(
        vault_files(&root),
        before,
        "a mission never writes the vault"
    );
    let again = deliver::deliver(&root, &m, None, false, false).unwrap();
    assert!(
        again
            .iter()
            .all(|d| d.pending.is_empty() && d.skipped.contains("already queued"))
    );

    // The mission's memory is a pack.
    let out = dir.path().join("book.rl");
    let report = m.export(&out, false).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(
        report
            .packs
            .iter()
            .any(|p| p.name == "mission-the-lighthouse-archive")
    );
    assert!(report.packs.iter().any(|p| p.name == "novel"));
}

#[test]
fn the_budget_pauses_a_run_and_a_new_run_resumes_it() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = vault(dir.path());
    let (url, _) = serve();
    let env = env(&root, &url);
    // The planner uses 3 calls of 29 tokens; one writer task 3 more.
    let m = new_mission(&root, &env, Vec::new(), Some(87 + 60));
    run::plan(&env, &m, false).unwrap();
    plan::approve(&m).unwrap();
    let opts = RunOptions {
        parallel: 1,
        ..RunOptions::default()
    };
    let s = run::run(&env, &m, &opts, &quiet).unwrap();
    assert_eq!(s.status, "paused");
    assert!(s.reason.starts_with("budget"), "{}", s.reason);
    assert_eq!(s.started, 1);
    let info = m.info().unwrap();
    assert_eq!(
        (info.status.as_str(), info.used_tokens),
        ("paused", 87 + 87)
    );

    // A run killed mid-task leaves it `running`; the next run starts it again.
    m.graph()
        .transaction(
            &[
                "MATCH (t:Task {key: 'task:cast'}) SET t.status = 'running'",
                "MATCH (m:Mission) SET m.budget_tokens = 1000000",
            ],
            &params! {},
        )
        .unwrap();
    let s = run::run(
        &env,
        &m,
        &RunOptions {
            max_tasks: Some(1),
            ..opts.clone()
        },
        &quiet,
    )
    .unwrap();
    assert_eq!((s.started, s.status.as_str()), (1, "paused"));
    assert_eq!(tasks(&m)["task:cast"].status, "done");
    let s = run::run(
        &env,
        &m,
        &RunOptions {
            until: Some("ch-2".into()),
            ..opts.clone()
        },
        &quiet,
    )
    .unwrap();
    assert_eq!(s.reason, "--until reached");
    let t = tasks(&m);
    assert_eq!(t["task:ch-2/rev-1"].status, "done");
    assert_eq!(t["task:ch-3"].status, "planned", "--until leaves the rest");
    let s = run::run(&env, &m, &opts, &quiet).unwrap();
    assert_eq!(s.status, "done");
}

#[test]
fn one_process_runs_a_mission_at_a_time() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = vault(dir.path());
    let (url, _) = serve();
    let env = env(&root, &url);
    let m = new_mission(&root, &env, Vec::new(), None);
    run::plan(&env, &m, false).unwrap();
    plan::approve(&m).unwrap();
    let server = monk_graph::serve::Server::start(Path::new("relate"), &m.paths.graph).unwrap();
    // Reads still work beside it; a second runner does not start.
    assert_eq!(m.info().unwrap().status, "approved");
    let e = run::run(&env, &m, &RunOptions::default(), &quiet).unwrap_err();
    assert!(matches!(e, MissionError::Busy(_)), "{e}");
    server.stop();
    assert_eq!(mission::list(&root, &env.config).len(), 1);
}
