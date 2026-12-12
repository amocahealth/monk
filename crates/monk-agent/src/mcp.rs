//! `monk mcp`: Monk's tools for other agents, over the Model Context
//! Protocol on stdio (newline-delimited JSON-RPC 2.0).
//!
//! The server is dual-era: a modern client (protocol 2026-07-28) sends its
//! version in each request's `_meta` and may call `server/discover`; a
//! legacy client (2025-11-25 and earlier) opens with `initialize`.
//!
//! Read tools answer at once. Write tools never write: the call is queued in
//! `.monk/agent/pending/` and the user reviews it in Monk (`monk proposals
//! review`), where it is logged and written like any approval.

use std::io::{BufRead, Write};

use serde_json::{Map, Value, json};

use crate::AgentError;
use crate::pending;
use crate::tools::{Outcome, Tools};

/// The revision served statelessly.
pub const MODERN: &str = "2026-07-28";
/// Revisions served after an `initialize` handshake, newest first.
pub const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT: &str = "io.modelcontextprotocol/clientInfo";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";
const UNSUPPORTED_VERSION: i64 = -32022;

const INSTRUCTIONS: &str = "Monk is the user's Markdown notes vault. Search before answering \
(search_notes, semantic_search), read a note before quoting it, and follow links with \
note_links; note_outline and read_section read a long note by its headings. graph_query \
and recall are read-only. propose_edit, create_note, rename_note, rename_heading, \
fix_links and remember never write: they queue a proposal that the user reviews in \
Monk; say so, and do not claim the change was made.";

/// Tools a client may only propose.
pub const WRITES: &[&str] = &[
    "propose_edit",
    "create_note",
    "create_report",
    "rename_note",
    "rename_heading",
    "fix_links",
    "graph_write",
    "remember",
];

/// `monk mcp`: an MCP server over stdio, serving the agent's tools. Writes are queued for review, never applied.
pub struct Server {
    tools: Tools,
    /// Runs before every tool call, to bring the graph up to date.
    refresh: Box<dyn FnMut(&mut Tools)>,
    /// The version an `initialize` agreed on, for a legacy client.
    legacy: Option<String>,
    client: String,
}

impl Server {
    /// A server for `tools`. `refresh` runs before every tool call.
    pub fn new(tools: Tools, refresh: Box<dyn FnMut(&mut Tools)>) -> Server {
        Server {
            tools,
            refresh,
            legacy: None,
            client: String::new(),
        }
    }

    /// Serve until `input` ends.
    pub fn run(&mut self, input: impl BufRead, mut output: impl Write) -> Result<(), AgentError> {
        for line in input.split(b'\n') {
            // A line that is not UTF-8 is a parse error, not the end.
            let line = String::from_utf8_lossy(&line?).into_owned();
            if line.trim().is_empty() {
                continue;
            }
            if let Some(reply) = self.handle(&line) {
                writeln!(output, "{reply}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// One message in, at most one message out (none for a notification).
    pub fn handle(&mut self, line: &str) -> Option<Value> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(error(
                    Value::Null,
                    -32700,
                    &format!("parse error: {e}"),
                    None,
                ));
            }
        };
        let Some(obj) = msg.as_object() else {
            return Some(error(
                Value::Null,
                -32600,
                "expected a JSON-RPC object",
                None,
            ));
        };
        let id = obj.get("id").cloned();
        let Some(id) = id else {
            return None; // a notification (initialized, cancelled): nothing to say
        };
        let method = match obj.get("method") {
            Some(Value::String(m)) => m.as_str(),
            // A response to nothing we asked.
            None if obj.contains_key("result") || obj.contains_key("error") => return None,
            _ => return Some(error(id, -32600, "a request needs a string `method`", None)),
        };
        let params = obj
            .get("params")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        Some(match self.dispatch(method, &params) {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, message, data)) => error(id, code, &message, data),
        })
    }

    fn dispatch(
        &mut self,
        method: &str,
        params: &Map<String, Value>,
    ) -> Result<Value, (i64, String, Option<Value>)> {
        // Legacy clients may ping before the handshake.
        if method == "ping" && params.get("_meta").is_none() && self.legacy.is_none() {
            return Ok(json!({}));
        }
        if method == "initialize" {
            let asked = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let version = LEGACY.iter().find(|v| **v == asked).unwrap_or(&LEGACY[0]);
            self.legacy = Some((*version).to_owned());
            self.client = name_of(params.get("clientInfo"));
            return Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": server_info(),
                "instructions": INSTRUCTIONS,
            }));
        }
        let meta = params.get("_meta").and_then(Value::as_object);
        let modern = match meta
            .and_then(|m| m.get(META_VERSION))
            .and_then(Value::as_str)
        {
            Some(MODERN) => true,
            Some(other) => {
                return Err((
                    UNSUPPORTED_VERSION,
                    "Unsupported protocol version".into(),
                    Some(json!({"supported": supported(), "requested": other})),
                ));
            }
            None if self.legacy.is_some() => false,
            None => {
                return Err((
                    -32602,
                    format!(
                        "no protocol version: send `_meta.{META_VERSION}` ({MODERN}) or `initialize` first"
                    ),
                    Some(json!({"supported": supported()})),
                ));
            }
        };
        if modern && let Some(c) = meta.and_then(|m| m.get(META_CLIENT)) {
            self.client = name_of(Some(c));
        }
        let mut result = match method {
            "server/discover" => json!({
                "supportedVersions": supported(),
                "capabilities": {"tools": {}},
                "instructions": INSTRUCTIONS,
                "ttlMs": 3_600_000,
                "cacheScope": "private",
            }),
            "ping" if !modern => json!({}),
            "tools/list" => {
                let mut r = json!({"tools": self.list()});
                if modern {
                    r["ttlMs"] = json!(3_600_000);
                    r["cacheScope"] = json!("private");
                }
                r
            }
            "tools/call" => self.call(params)?,
            _ => return Err((-32601, format!("method not found: {method}"), None)),
        };
        if modern {
            result["resultType"] = json!("complete");
            result["_meta"] = json!({ META_SERVER: server_info() });
        }
        Ok(result)
    }

    /// Monk's tools in MCP's shape, in a fixed order.
    fn list(&self) -> Vec<Value> {
        self.tools
            .definitions()
            .into_iter()
            .map(|t| {
                let name = t["name"].as_str().unwrap_or_default().to_owned();
                let write = WRITES.contains(&name.as_str());
                let mut description = t["description"].as_str().unwrap_or_default().to_owned();
                if write {
                    description.push_str(
                        " Over MCP this queues a proposal for the user to review in Monk; nothing is written until they approve it.",
                    );
                }
                json!({
                    "name": name,
                    "description": description,
                    "inputSchema": t["input_schema"],
                    "annotations": {
                        "readOnlyHint": !write,
                        "destructiveHint": false,
                        "openWorldHint": false,
                    },
                })
            })
            .collect()
    }

    fn call(&mut self, params: &Map<String, Value>) -> Result<Value, (i64, String, Option<Value>)> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or((-32602, "tools/call needs a `name`".into(), None))?
            .to_owned();
        if !self
            .tools
            .definitions()
            .iter()
            .any(|t| t["name"] == name.as_str())
        {
            return Err((-32602, format!("unknown tool: {name}"), None));
        }
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        (self.refresh)(&mut self.tools);
        let (text, is_error) = match self.tools.call(&name, &args) {
            Ok(Outcome::Done(t)) => (t, false),
            Ok(Outcome::Failed(t)) => (t, true),
            // Checked now so a bad edit fails here, but queued, not written.
            Ok(Outcome::Propose(p)) => {
                match pending::save(self.tools.vault.root(), &name, &args, &self.client) {
                    Ok(id) => (
                        format!(
                            "Queued as proposal {id} ({} {}). Nothing is written until the user approves it in Monk (`monk proposals review`).",
                            p.tool(),
                            p.target()
                        ),
                        false,
                    ),
                    Err(e) => (format!("could not queue the proposal: {e}"), true),
                }
            }
            Err(e) => (e.to_string(), true),
        };
        Ok(json!({
            "content": [{"type": "text", "text": text}],
            "isError": is_error,
        }))
    }
}

fn supported() -> Vec<&'static str> {
    std::iter::once(MODERN)
        .chain(LEGACY.iter().copied())
        .collect()
}

fn server_info() -> Value {
    json!({"name": "monk", "version": env!("CARGO_PKG_VERSION")})
}

fn name_of(info: Option<&Value>) -> String {
    info.and_then(|i| i["name"].as_str())
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect()
}

fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut e = json!({"code": code, "message": message});
    if let Some(d) = data {
        e["data"] = d;
    }
    json!({"jsonrpc": "2.0", "id": id, "error": e})
}
