//! A fake language server for tests (the `fake` feature): it runs on a
//! thread, over any pair of streams, keeps the open documents' text from
//! the changes it is sent, and answers from that text alone.
//!
//! - Diagnostics: an error on each `bad`.
//! - Completion: `println!` (a snippet), `print` (an edit over the word),
//!   `fmt_all` (an import added when resolved).
//! - Hover: the word under the position, as Markdown.
//! - Definition, references, rename: the word's occurrences in the open
//!   documents (definition: the first).
//! - Formatting: trailing spaces removed.
//! - Code actions: "Replace with good" on a `bad` in the range.
//! - `fake/text` (a document's text), `fake/config` (what it was told by
//!   `workspace/configuration`), `fake/applyEdit` (it asks the client for
//!   an edit), `fake/crash` (it exits without a shutdown).

use std::collections::BTreeMap;
use std::io::{BufReader, Read, Write};

use lsp_types::TextDocumentContentChangeEvent;
use serde_json::{Value, json};

use crate::pos::{self, Encoding, LineIndex};
use crate::rpc::{self, Id, Message, Notification, Request, Response};

struct Fake {
    out: Box<dyn Write + Send>,
    enc: Encoding,
    docs: BTreeMap<String, String>,
    config: Value,
    waiting: Option<Id>,
}

/// Serve on `input` and `output` until `exit` or `fake/crash`, offering
/// the position encoding `encoding` (`utf-8` or `utf-16`).
pub fn serve(encoding: &str, input: impl Read, output: impl Write + Send + 'static) {
    let mut r = BufReader::new(input);
    let mut f = Fake {
        out: Box::new(output),
        enc: Encoding::Utf16,
        docs: BTreeMap::new(),
        config: Value::Null,
        waiting: None,
    };
    while let Ok(Some(msg)) = rpc::read(&mut r) {
        match msg {
            Message::Request(req) => {
                if let Some(result) = f.answer(encoding, &req) {
                    f.send(Message::Response(Response {
                        id: Some(req.id),
                        result: Ok(result),
                    }));
                }
            }
            Message::Response(resp) => match resp.id {
                Some(Id::Str(s)) if s == "config" => f.config = resp.result.unwrap_or(Value::Null),
                Some(Id::Str(s)) if s == "edit" => {
                    if let Some(id) = f.waiting.take() {
                        f.send(Message::Response(Response {
                            id: Some(id),
                            result: resp.result,
                        }));
                    }
                }
                _ => {}
            },
            Message::Notification(n) => {
                if !f.notified(n) {
                    return;
                }
            }
        }
    }
}

fn word_at(text: &str, at: usize) -> Option<(usize, usize)> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(i, _)| at + i);
    (start < end).then_some((start, end))
}

fn occurrences(text: &str, word: &str) -> Vec<usize> {
    text.match_indices(word)
        .filter(|(i, _)| word_at(text, *i) == Some((*i, i + word.len())))
        .map(|(i, _)| i)
        .collect()
}

impl Fake {
    fn send(&mut self, m: Message) {
        let _ = rpc::write(self.out.as_mut(), &m);
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(Message::Notification(Notification {
            method: method.into(),
            params,
        }));
    }

    fn index<'a>(&self, text: &'a str) -> LineIndex<'a> {
        LineIndex::new(text, self.enc)
    }

    fn publish(&mut self, uri: &str) {
        let text = self.docs.get(uri).cloned().unwrap_or_default();
        let index = self.index(&text);
        let diags: Vec<Value> = occurrences(&text, "bad")
            .into_iter()
            .map(|i| json!({ "range": index.range(i, i + 3), "message": "bad here", "severity": 1, "source": "fake" }))
            .collect();
        self.notify(
            "textDocument/publishDiagnostics",
            json!({ "uri": uri, "diagnostics": diags }),
        );
    }

    /// The document and byte offset a request's position names.
    fn at(&self, params: &Value) -> Option<(String, String, usize)> {
        let uri = params["textDocument"]["uri"].as_str()?.to_owned();
        let text = self.docs.get(&uri)?.clone();
        let p: lsp_types::Position = serde_json::from_value(params["position"].clone()).ok()?;
        let at = self.index(&text).offset(p);
        Some((uri, text, at))
    }

    fn word(&self, params: &Value) -> Option<String> {
        let (_, text, at) = self.at(params)?;
        let (a, b) = word_at(&text, at)?;
        Some(text[a..b].to_owned())
    }

    /// Every occurrence of `word` in every document, as locations.
    fn locations(&self, word: &str) -> Vec<Value> {
        let mut out = Vec::new();
        for (uri, text) in &self.docs {
            let index = self.index(text);
            for i in occurrences(text, word) {
                out.push(json!({ "uri": uri, "range": index.range(i, i + word.len()) }));
            }
        }
        out
    }

    fn answer(&mut self, encoding: &str, req: &Request) -> Option<Value> {
        let p = &req.params;
        Some(match req.method.as_str() {
            "initialize" => {
                let offered = p["capabilities"]["general"]["positionEncodings"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|e| e == encoding));
                let chosen = if offered { encoding } else { "utf-16" };
                if chosen == "utf-8" {
                    self.enc = Encoding::Utf8;
                }
                json!({ "capabilities": {
                    "positionEncoding": chosen,
                    "textDocumentSync": { "openClose": true, "change": 2, "save": { "includeText": true } },
                    "completionProvider": { "triggerCharacters": ["."], "resolveProvider": true },
                    "hoverProvider": true,
                    "definitionProvider": true,
                    "referencesProvider": true,
                    "renameProvider": true,
                    "documentFormattingProvider": true,
                    "codeActionProvider": true,
                }, "serverInfo": { "name": "fake" } })
            }
            "textDocument/completion" => {
                let (_, text, at) = self.at(p)?;
                let start = word_at(&text, at).map_or(at, |(a, _)| a);
                let index = self.index(&text);
                json!({ "isIncomplete": false, "items": [
                    { "label": "println!", "kind": 3, "insertTextFormat": 2,
                      "insertText": "println!(\"${1:text}\")$0", "detail": "macro" },
                    { "label": "print", "kind": 3, "sortText": "b",
                      "textEdit": { "range": index.range(start, at), "newText": "print" } },
                    { "label": "fmt_all", "kind": 3, "sortText": "c", "data": 1 },
                ] })
            }
            "completionItem/resolve" => {
                let mut item = p.clone();
                if item["label"] == "fmt_all" {
                    item["additionalTextEdits"] = json!([{
                        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                        "newText": "use fmt::all;\n",
                    }]);
                    item["documentation"] =
                        json!({ "kind": "markdown", "value": "Formats **all**." });
                }
                item
            }
            "textDocument/hover" => match self.word(p) {
                Some(w) => {
                    json!({ "contents": { "kind": "markdown", "value": format!("```rust\nfn {w}()\n```\nThe `{w}` function.") } })
                }
                None => Value::Null,
            },
            "textDocument/definition" => match self.word(p) {
                Some(w) => self.locations(&w).into_iter().next().unwrap_or(Value::Null),
                None => Value::Null,
            },
            "textDocument/references" => match self.word(p) {
                Some(w) => Value::Array(self.locations(&w)),
                None => Value::Null,
            },
            "textDocument/rename" => {
                let Some(w) = self.word(p) else {
                    return Some(Value::Null);
                };
                let new = p["newName"].as_str().unwrap_or("").to_owned();
                let mut changes = serde_json::Map::new();
                for (uri, text) in &self.docs {
                    let index = self.index(text);
                    let edits: Vec<Value> = occurrences(text, &w)
                        .into_iter()
                        .map(|i| json!({ "range": index.range(i, i + w.len()), "newText": new }))
                        .collect();
                    if !edits.is_empty() {
                        changes.insert(uri.clone(), Value::Array(edits));
                    }
                }
                json!({ "changes": changes })
            }
            "textDocument/formatting" => {
                let uri = p["textDocument"]["uri"].as_str()?;
                let text = self.docs.get(uri)?.clone();
                let index = self.index(&text);
                let mut edits = Vec::new();
                let mut start = 0;
                for line in text.split_inclusive('\n') {
                    let body = line.trim_end_matches('\n');
                    let kept = body.trim_end_matches(' ').len();
                    if kept < body.len() {
                        edits.push(json!({ "range": index.range(start + kept, start + body.len()), "newText": "" }));
                    }
                    start += line.len();
                }
                Value::Array(edits)
            }
            "textDocument/codeAction" => {
                let uri = p["textDocument"]["uri"].as_str()?.to_owned();
                let text = self.docs.get(&uri)?.clone();
                let range: lsp_types::Range = serde_json::from_value(p["range"].clone()).ok()?;
                let index = self.index(&text);
                let (a, b) = index.bytes(range);
                let hit = occurrences(&text, "bad")
                    .into_iter()
                    .find(|&i| i <= b && i + 3 >= a);
                match hit {
                    Some(i) => json!([{
                        "title": "Replace with good",
                        "kind": "quickfix",
                        "isPreferred": true,
                        "edit": { "changes": { uri: [{ "range": index.range(i, i + 3), "newText": "good" }] } },
                    }]),
                    None => json!([]),
                }
            }
            "fake/text" => {
                let uri = p["uri"].as_str().unwrap_or("");
                json!(self.docs.get(uri))
            }
            "fake/config" => self.config.clone(),
            "fake/applyEdit" => {
                self.waiting = Some(req.id.clone());
                self.send(Message::Request(Request {
                    id: Id::Str("edit".into()),
                    method: "workspace/applyEdit".into(),
                    params: json!({ "label": "Fix", "edit": p.clone() }),
                }));
                return None;
            }
            "fake/never" => return None,
            _ => Value::Null,
        })
    }

    /// A notification; false: stop serving.
    fn notified(&mut self, n: Notification) -> bool {
        let p = &n.params;
        match n.method.as_str() {
            "initialized" => {
                self.send(Message::Request(Request {
                    id: Id::Str("config".into()),
                    method: "workspace/configuration".into(),
                    params: json!({ "items": [{ "section": "fake.deep" }, { "section": "other" }] }),
                }));
                for value in [
                    json!({ "kind": "begin", "title": "Indexing", "percentage": 0 }),
                    json!({ "kind": "report", "message": "1/2", "percentage": 50 }),
                    json!({ "kind": "end" }),
                ] {
                    self.notify("$/progress", json!({ "token": 7, "value": value }));
                }
            }
            "textDocument/didOpen" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_owned();
                let text = p["textDocument"]["text"].as_str().unwrap_or("").to_owned();
                self.docs.insert(uri.clone(), text);
                self.publish(&uri);
            }
            "textDocument/didChange" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_owned();
                let changes: Vec<TextDocumentContentChangeEvent> =
                    serde_json::from_value(p["contentChanges"].clone()).unwrap_or_default();
                let text = self.docs.get(&uri).cloned().unwrap_or_default();
                self.docs
                    .insert(uri.clone(), pos::apply_changes(&text, &changes, self.enc));
                self.publish(&uri);
            }
            "textDocument/didClose" => {
                if let Some(uri) = p["textDocument"]["uri"].as_str() {
                    self.docs.remove(uri);
                }
            }
            "fake/crash" | "exit" => return false,
            _ => {}
        }
        true
    }
}

/// Start the fake on a thread and connect a client to it over pipes.
pub fn start(
    encoding: &'static str,
    root: &std::path::Path,
    settings: Value,
    sink: crate::Sink,
) -> Result<(crate::Client, std::thread::JoinHandle<()>), crate::Error> {
    // `pipe()` gives (reader, writer).
    let (server_in, client_out) = std::io::pipe()?;
    let (client_in, server_out) = std::io::pipe()?;
    let handle = std::thread::spawn(move || serve(encoding, server_in, server_out));
    let client = crate::Client::connect(
        "fake",
        root,
        Box::new(client_in),
        Box::new(client_out),
        settings,
        sink,
        std::time::Duration::from_secs(5),
    )?;
    Ok((client, handle))
}
