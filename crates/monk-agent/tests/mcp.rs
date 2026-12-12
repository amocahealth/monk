//! `monk mcp` in-process over newline-delimited JSON-RPC, both protocol
//! eras, and the review of what it queued. Needs `relate` (skipped
//! without it).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Cursor;
use std::path::Path;

use monk_agent::mcp::{LEGACY, MODERN, Server};
use monk_agent::{Approver, Decision, Proposal, Tools, pending};
use monk_graph::{Relate, index_vault};
use monk_vault::Vault;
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

fn setup(dir: &Path) -> (Vault, Relate) {
    let root = dir.join("vault");
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(root.join("Dune.md"), "# Dune\nBy [[Frank Herbert]].\n").unwrap();
    fs::write(root.join("Frank Herbert.md"), "# Frank Herbert\nAuthor.\n").unwrap();
    let vault = Vault::open(&root).unwrap();
    let relate = Relate::new("relate", root.join(".monk/graph"));
    index_vault(&vault, &relate, 0).unwrap();
    (vault, relate)
}

fn server(vault: &Vault, relate: &Relate) -> Server {
    let tools = Tools::new(
        Vault::open(vault.root()).unwrap(),
        relate.clone(),
        10,
        50,
        None,
    );
    Server::new(tools, Box::new(|t: &mut Tools| t.refresh()))
}

/// Send each message as one line; return the replies by id.
fn exchange(s: &mut Server, msgs: &[Value]) -> Vec<Value> {
    let input: String = msgs.iter().map(|m| format!("{m}\n")).collect();
    let mut out = Vec::new();
    s.run(Cursor::new(input), &mut out).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn meta() -> Value {
    json!({"io.modelcontextprotocol/protocolVersion": MODERN,
           "io.modelcontextprotocol/clientInfo": {"name": "test-client", "version": "1"},
           "io.modelcontextprotocol/clientCapabilities": {}})
}

#[test]
fn legacy_clients_initialize_then_list_and_call() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (vault, relate) = setup(dir.path());
    let mut s = server(&vault, &relate);
    let r = exchange(
        &mut s,
        &[
            json!({"jsonrpc": "2.0", "id": 0, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "claude-code", "version": "2"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
                "name": "read_note", "arguments": {"note": "Dune"}}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
                "name": "read_note", "arguments": {"note": "Nope"}}}),
            json!({"jsonrpc": "2.0", "id": 5, "method": "ping"}),
            json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {
                "name": "rm_rf", "arguments": {}}}),
        ],
    );
    assert_eq!(r.len(), 7, "no reply to the notification: {r:?}");
    assert_eq!(r[0]["error"]["code"], -32602, "before initialize");
    assert_eq!(r[1]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(r[1]["result"]["serverInfo"]["name"], "monk");
    let tools = r[2]["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(
        names.starts_with(&["search_notes", "read_note"]),
        "{names:?}"
    );
    let create = tools.iter().find(|t| t["name"] == "create_note").unwrap();
    assert_eq!(create["annotations"]["readOnlyHint"], false);
    for name in ["vault_schema", "run_view"] {
        let t = tools.iter().find(|t| t["name"] == name).unwrap();
        assert_eq!(t["annotations"]["readOnlyHint"], true, "{name}");
    }
    assert_eq!(create["inputSchema"]["type"], "object");
    assert!(r[2]["result"].get("resultType").is_none(), "legacy shape");
    let text = r[3]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("By [[Frank Herbert]]."), "{text}");
    assert_eq!(r[3]["result"]["isError"], false);
    assert_eq!(r[4]["result"]["isError"], true);
    assert_eq!(r[5]["result"], json!({}));
    assert_eq!(r[6]["error"]["code"], -32602);
    // An unknown legacy version gets the newest legacy one.
    let mut s = server(&vault, &relate);
    let r = exchange(
        &mut s,
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                 "params": {"protocolVersion": "2099-01-01"}})],
    );
    assert_eq!(r[0]["result"]["protocolVersion"], LEGACY[0]);

    // A ping before the handshake is answered; a request without a string
    // method gets an error, not silence; a line that is not UTF-8 is a
    // parse error and the server keeps going.
    let mut s = server(&vault, &relate);
    let mut input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n".to_vec();
    input.extend(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":7}\n");
    input.extend(b"\xff\xfe\n");
    input.extend(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{}}\n");
    input.extend(b"{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"ping\"}\n");
    let mut out = Vec::new();
    s.run(Cursor::new(input), &mut out).unwrap();
    let r: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(r.len(), 4, "no reply to a response: {r:?}");
    assert_eq!(r[0]["result"], json!({}));
    assert_eq!(r[1]["error"]["code"], -32600);
    assert_eq!(r[2]["error"]["code"], -32700);
    assert_eq!(r[3]["id"], 4);
}

struct Approve;
impl Approver for Approve {
    fn decide(&mut self, _: &Proposal) -> Decision {
        Decision::Approve
    }
}

#[test]
fn modern_clients_are_stateless_and_writes_wait_for_review() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (vault, relate) = setup(dir.path());
    let mut s = server(&vault, &relate);
    let r = exchange(
        &mut s,
        &[
            json!({"jsonrpc": "2.0", "id": "d", "method": "server/discover", "params": {"_meta": meta()}}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {
                "_meta": {"io.modelcontextprotocol/protocolVersion": "1900-01-01"}}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {"_meta": meta()}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"_meta": meta(),
                "name": "create_note",
                "arguments": {"path": "Ideas/Spice.md", "content": "# Spice\n", "reason": "r"}}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "ping", "params": {"_meta": meta()}}),
            "not json".into(),
        ],
    );
    let d = &r[0]["result"];
    assert_eq!(d["resultType"], "complete");
    assert_eq!(d["supportedVersions"][0], MODERN);
    assert_eq!(d["capabilities"], json!({"tools": {}}));
    assert_eq!(
        d["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "monk"
    );
    assert!(d["ttlMs"].is_u64() && d["cacheScope"] == "private");
    assert_eq!(r[1]["error"]["code"], -32022);
    assert_eq!(r[1]["error"]["data"]["requested"], "1900-01-01");
    assert_eq!(r[2]["result"]["resultType"], "complete");
    let queued = r[3]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(queued.contains("Queued as proposal"), "{queued}");
    assert_eq!(r[4]["error"]["code"], -32601, "ping is gone in {MODERN}");
    assert_eq!(r[5]["error"]["code"], -32600, "a string is not a request");
    assert_eq!(s.handle("{oops").unwrap()["error"]["code"], -32700);

    // Nothing was written; the call waits in the queue.
    let root = vault.root();
    assert!(!root.join("Ideas/Spice.md").exists());
    let q = pending::list(root).unwrap();
    assert_eq!(q.len(), 1);
    assert_eq!(
        (q[0].tool.as_str(), q[0].client.as_str()),
        ("create_note", "test-client")
    );

    // Review approves it through the logged path.
    let mut tools = Tools::new(Vault::open(root).unwrap(), relate.clone(), 10, 50, None);
    let done = pending::review(&mut tools, &relate, &mut Approve).unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(
        fs::read_to_string(root.join("Ideas/Spice.md")).unwrap(),
        "# Spice\n"
    );
    assert!(pending::list(root).unwrap().is_empty());
    let log = fs::read_to_string(root.join(".monk/agent/approvals.jsonl")).unwrap();
    assert!(
        log.contains("\"approved\"") && log.contains("mcp:p-"),
        "{log}"
    );

    // A queued call that no longer applies is dropped, not written.
    pending::save(
        root,
        "create_note",
        &json!({"path": "Ideas/Spice.md", "content": "x", "reason": "r"}),
        "",
    )
    .unwrap();
    let done = pending::review(&mut tools, &relate, &mut Approve).unwrap();
    assert!(matches!(done[0].1, pending::Reviewed::Stale(_)), "{done:?}");
    assert_eq!(
        fs::read_to_string(root.join("Ideas/Spice.md")).unwrap(),
        "# Spice\n"
    );
    let log = fs::read_to_string(root.join(".monk/agent/approvals.jsonl")).unwrap();
    assert!(log.contains("\"dropped\""), "{log}");

    // Calls made in the same instant keep their order and both stay queued.
    let input = json!({"path": "A.md", "content": "x", "reason": "r"});
    let ids: Vec<String> = (0..5)
        .map(|_| pending::save(root, "create_note", &input, "").unwrap())
        .collect();
    let queued: Vec<String> = pending::list(root)
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(queued, ids);
}
