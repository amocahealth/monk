//! One language server: started as a child process in its own process
//! group (or, in tests, any pair of streams), initialized, then spoken to
//! with requests and notifications.
//!
//! A thread reads what the server sends. Answers go to the callback given
//! with each request; everything else the server says (diagnostics,
//! progress, messages, edits it wants made) goes to the [`Sink`] as an
//! [`Event`]. Callbacks and the sink run on that thread, so they should
//! only hand the value on (to a channel). The server's own requests that
//! need nothing from the user (`workspace/configuration`, progress tokens,
//! capability registrations) are answered here.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use lsp_types::notification::Notification as _;
use lsp_types::request::Request as _;
use lsp_types::{
    InitializeResult, MessageType, PublishDiagnosticsParams, ServerCapabilities,
    TextDocumentSyncCapability, TextDocumentSyncKind, Uri, WorkspaceEdit,
};
use serde_json::{Value, json};

use crate::pos::{Encoding, Splice, content_changes};
use crate::rpc::{self, Id, Message, Notification, Request, Response, ResponseError};
use crate::{Error, uri};

/// Lines of the server's log (its stderr and `window/logMessage`) kept.
pub const LOG_LINES: usize = 400;

/// Where events go. Called on the client's reader thread.
pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

type Callback = Box<dyn FnOnce(Result<Value, Error>) + Send>;

/// How to start a server.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    /// Its name, for the user (`rust-analyzer`).
    pub name: String,
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// Its settings, an object keyed by section as in VS Code's
    /// `settings.json` (`{"rust-analyzer": {"check": {...}}}`), served to
    /// `workspace/configuration`.
    pub settings: Value,
    /// The section sent as `initializationOptions` too, for servers that
    /// read their settings from there.
    pub init_section: Option<String>,
}

/// Work the server reports (`$/progress`): indexing, building.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// Its token, the same for each report of one piece of work.
    pub token: String,
    /// What the work is (`Indexing`).
    pub title: String,
    /// Where it is (`12/240 (core)`).
    pub message: Option<String>,
    /// How far, out of 100.
    pub percentage: Option<u32>,
    /// It finished.
    pub done: bool,
}

/// Something the server said.
#[derive(Debug)]
pub enum Event {
    /// The problems in a file, replacing those it sent before.
    Diagnostics(PublishDiagnosticsParams),
    /// Work begun, moving on, or done.
    Progress(Progress),
    /// A message for the user (`window/showMessage`).
    Message {
        /// Error, warning, info or log.
        kind: MessageType,
        /// The text.
        text: String,
    },
    /// The server asks for an edit across files (`workspace/applyEdit`),
    /// after a command it ran. Answer with [`Reply::done`]; dropping the
    /// reply answers "not applied".
    ApplyEdit {
        /// The edit.
        edit: WorkspaceEdit,
        /// What it is, if the server said.
        label: Option<String>,
        /// The answer to send.
        reply: Reply,
    },
    /// The server exited on its own (not through [`Client::stop`]).
    Exited {
        /// Its exit code, if it had one.
        code: Option<i32>,
    },
}

/// The answer to the server's `workspace/applyEdit`, sent once.
#[derive(Debug)]
pub struct Reply {
    inner: Weak<Inner>,
    id: Option<Id>,
}

impl Reply {
    /// Tell the server whether the edit was made.
    pub fn done(mut self, applied: bool, why: Option<String>) {
        self.send(applied, why);
    }

    fn send(&mut self, applied: bool, why: Option<String>) {
        let (Some(id), Some(inner)) = (self.id.take(), self.inner.upgrade()) else {
            return;
        };
        let mut result = json!({ "applied": applied });
        if let Some(why) = why {
            result["failureReason"] = why.into();
        }
        inner.respond(id, Ok(result));
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.send(false, Some("Monk did not make the edit".into()));
    }
}

/// A running server. Clones share it; it stops when the last one goes.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("name", &self.inner.name)
            .field("alive", &self.is_alive())
            .finish_non_exhaustive()
    }
}

struct Inner {
    name: String,
    root: PathBuf,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    next: AtomicI64,
    pending: Mutex<HashMap<i64, Callback>>,
    caps: OnceLock<ServerCapabilities>,
    encoding: OnceLock<Encoding>,
    settings: Mutex<Value>,
    sink: Sink,
    alive: AtomicBool,
    stopping: AtomicBool,
    child: Mutex<Option<Child>>,
    log: Mutex<VecDeque<String>>,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner").field("name", &self.name).finish()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn send(&self, msg: &Message) -> Result<(), Error> {
        let mut w = lock(&self.writer);
        let Some(out) = w.as_mut() else {
            return Err(Error::Exited);
        };
        if let Err(e) = rpc::write(out.as_mut(), msg) {
            *w = None;
            return Err(Error::Io(e));
        }
        Ok(())
    }

    fn respond(&self, id: Id, result: Result<Value, ResponseError>) {
        let _ = self.send(&Message::Response(Response {
            id: Some(id),
            result,
        }));
    }

    fn note(&self, line: String) {
        let mut log = lock(&self.log);
        if log.len() == LOG_LINES {
            log.pop_front();
        }
        log.push_back(line);
    }

    /// A message read from the server.
    fn dispatch(self: &Arc<Inner>, msg: Message) {
        match msg {
            Message::Response(r) => {
                let Some(Id::Num(id)) = r.id else { return };
                let cb = lock(&self.pending).remove(&id);
                if let Some(cb) = cb {
                    cb(r.result.map_err(Error::Server));
                }
            }
            Message::Notification(n) => self.notified(n),
            Message::Request(r) => self.asked(r),
        }
    }

    fn notified(&self, n: Notification) {
        match n.method.as_str() {
            lsp_types::notification::PublishDiagnostics::METHOD => {
                match serde_json::from_value::<PublishDiagnosticsParams>(n.params) {
                    Ok(p) => (self.sink)(Event::Diagnostics(p)),
                    Err(e) => self.note(format!("monk: bad diagnostics: {e}")),
                }
            }
            lsp_types::notification::Progress::METHOD => {
                if let Some(p) = progress(&n.params) {
                    (self.sink)(Event::Progress(p));
                }
            }
            lsp_types::notification::ShowMessage::METHOD => {
                let kind =
                    serde_json::from_value(n.params["type"].clone()).unwrap_or(MessageType::INFO);
                let text = n.params["message"].as_str().unwrap_or("").to_owned();
                self.note(text.clone());
                (self.sink)(Event::Message { kind, text });
            }
            lsp_types::notification::LogMessage::METHOD => {
                let text = n.params["message"].as_str().unwrap_or("");
                self.note(text.to_owned());
            }
            _ => {}
        }
    }

    /// A request from the server.
    fn asked(self: &Arc<Inner>, r: Request) {
        use lsp_types::request as req;
        let ok = |v: Value| Ok(v);
        let result = match r.method.as_str() {
            req::WorkspaceConfiguration::METHOD => {
                let settings = lock(&self.settings).clone();
                let items = r.params["items"].as_array().cloned().unwrap_or_default();
                let answers: Vec<Value> = items
                    .iter()
                    .map(|item| match item["section"].as_str() {
                        Some(section) => section_of(&settings, section),
                        None => settings.clone(),
                    })
                    .collect();
                ok(Value::Array(answers))
            }
            req::WorkspaceFoldersRequest::METHOD => ok(json!([{
                "uri": uri::from_path(&self.root).as_str(),
                "name": folder_name(&self.root),
            }])),
            req::WorkDoneProgressCreate::METHOD
            | req::RegisterCapability::METHOD
            | req::UnregisterCapability::METHOD
            | req::WorkspaceDiagnosticRefresh::METHOD
            | req::InlayHintRefreshRequest::METHOD
            | req::SemanticTokensRefresh::METHOD
            | req::CodeLensRefresh::METHOD
            | req::InlineValueRefreshRequest::METHOD => ok(Value::Null),
            req::ShowMessageRequest::METHOD => {
                let kind =
                    serde_json::from_value(r.params["type"].clone()).unwrap_or(MessageType::INFO);
                let text = r.params["message"].as_str().unwrap_or("").to_owned();
                (self.sink)(Event::Message { kind, text });
                ok(Value::Null)
            }
            req::ApplyWorkspaceEdit::METHOD => {
                match serde_json::from_value::<WorkspaceEdit>(r.params["edit"].clone()) {
                    Ok(edit) => {
                        let label = r.params["label"].as_str().map(str::to_owned);
                        let reply = Reply {
                            inner: Arc::downgrade(self),
                            id: Some(r.id),
                        };
                        (self.sink)(Event::ApplyEdit { edit, label, reply });
                        return;
                    }
                    Err(e) => Err(ResponseError {
                        code: -32602,
                        message: format!("a bad edit: {e}"),
                        data: None,
                    }),
                }
            }
            _ => Err(ResponseError {
                code: rpc::METHOD_NOT_FOUND,
                message: format!("Monk does not handle {}", r.method),
                data: None,
            }),
        };
        self.respond(r.id, result);
    }

    /// The server is gone: every waiting request fails.
    fn gone(&self) {
        self.alive.store(false, Ordering::SeqCst);
        *lock(&self.writer) = None;
        let waiting: Vec<Callback> = lock(&self.pending).drain().map(|(_, cb)| cb).collect();
        for cb in waiting {
            cb(Err(Error::Exited));
        }
    }

    fn kill(&self) {
        let Some(mut child) = lock(&self.child).take() else {
            return;
        };
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        // The server leads its own process group: its helpers (a build,
        // a proc-macro server) go with it.
        #[cfg(unix)]
        {
            let _ = Command::new("kill")
                .arg("-KILL")
                .arg(format!("-{}", child.id()))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        *lock(&self.writer) = None;
        self.kill();
    }
}

/// The value at the dotted `section` of `settings` (`null` if absent).
fn section_of(settings: &Value, section: &str) -> Value {
    let mut at = settings;
    // A flat key (`"rust-analyzer.check.command"`) or nested objects.
    if let Some(v) = settings.get(section) {
        return v.clone();
    }
    for part in section.split('.') {
        match at.get(part) {
            Some(v) => at = v,
            None => return Value::Null,
        }
    }
    at.clone()
}

fn folder_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// `$/progress` params as a [`Progress`] (only work-done progress).
fn progress(params: &Value) -> Option<Progress> {
    let token = match &params["token"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let v = &params["value"];
    let text = |k: &str| v[k].as_str().map(str::to_owned);
    let percentage = v["percentage"].as_u64().map(|p| p.min(100) as u32);
    match v["kind"].as_str()? {
        "begin" => Some(Progress {
            token,
            title: text("title").unwrap_or_default(),
            message: text("message"),
            percentage,
            done: false,
        }),
        "report" => Some(Progress {
            token,
            title: String::new(),
            message: text("message"),
            percentage,
            done: false,
        }),
        "end" => Some(Progress {
            token,
            title: String::new(),
            message: text("message"),
            percentage: None,
            done: true,
        }),
        _ => None,
    }
}

/// What Monk tells a server it can do.
fn client_capabilities() -> Value {
    json!({
        "general": {
            "positionEncodings": ["utf-8", "utf-16"],
        },
        "window": { "workDoneProgress": true, "showMessage": {} },
        "workspace": {
            "applyEdit": true,
            "configuration": true,
            "workspaceFolders": true,
            "workspaceEdit": {
                "documentChanges": true,
                "failureHandling": "abort",
            },
            "symbol": {},
        },
        "textDocument": {
            "synchronization": { "didSave": true, "willSave": false },
            "publishDiagnostics": { "relatedInformation": false, "versionSupport": true },
            "completion": {
                "contextSupport": true,
                "completionItem": {
                    "snippetSupport": true,
                    "documentationFormat": ["markdown", "plaintext"],
                    "deprecatedSupport": true,
                    "labelDetailsSupport": true,
                    "resolveSupport": { "properties": ["documentation", "detail", "additionalTextEdits"] },
                },
            },
            "hover": { "contentFormat": ["markdown", "plaintext"] },
            "signatureHelp": {
                "signatureInformation": {
                    "documentationFormat": ["markdown", "plaintext"],
                    "parameterInformation": { "labelOffsetSupport": true },
                },
            },
            "definition": { "linkSupport": true },
            "typeDefinition": { "linkSupport": true },
            "implementation": { "linkSupport": true },
            "references": {},
            "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
            "formatting": {},
            "rangeFormatting": {},
            "rename": { "prepareSupport": true },
            "codeAction": {
                "codeActionLiteralSupport": {
                    "codeActionKind": { "valueSet": [
                        "", "quickfix", "refactor", "refactor.extract", "refactor.inline",
                        "refactor.rewrite", "source", "source.organizeImports",
                    ] },
                },
                "resolveSupport": { "properties": ["edit"] },
                "dataSupport": true,
            },
        },
    })
}

impl Client {
    /// Start `spec` for the folder `root` and initialize it, waiting at
    /// most `timeout` for its answer. Blocks: call it off the UI thread.
    pub fn spawn(spec: &Spec, root: &Path, sink: Sink, timeout: Duration) -> Result<Client, Error> {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = monk_core::process::no_console(&mut cmd)
            .spawn()
            .map_err(|e| Error::Start {
                program: spec.program.display().to_string(),
                why: e.to_string(),
            })?;
        let (Some(stdin), Some(stdout), stderr) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err(Error::Start {
                program: spec.program.display().to_string(),
                why: "no pipes".into(),
            });
        };
        let client = Client::new(
            &spec.name,
            root,
            Box::new(stdin),
            spec.settings.clone(),
            sink,
        );
        *lock(&client.inner.child) = Some(child);
        if let Some(err) = stderr {
            let weak = Arc::downgrade(&client.inner);
            thread::Builder::new()
                .name(format!("lsp-{}-stderr", spec.name))
                .spawn(move || {
                    for line in BufReader::new(err).lines() {
                        let Ok(line) = line else { break };
                        let Some(inner) = weak.upgrade() else { break };
                        inner.note(line);
                    }
                })?;
        }
        client.read_from(Box::new(stdout))?;
        let init = spec
            .init_section
            .as_deref()
            .map(|s| section_of(&spec.settings, s))
            .filter(|v| !v.is_null());
        match client.initialize(init, timeout) {
            Ok(()) => Ok(client),
            Err(e) => {
                client.inner.kill();
                Err(e)
            }
        }
    }

    /// A server already running behind `reader` and `writer`, for tests
    /// and other transports: initialized before this returns.
    pub fn connect(
        name: &str,
        root: &Path,
        reader: Box<dyn Read + Send>,
        writer: Box<dyn Write + Send>,
        settings: Value,
        sink: Sink,
        timeout: Duration,
    ) -> Result<Client, Error> {
        let client = Client::new(name, root, writer, settings, sink);
        client.read_from(reader)?;
        client.initialize(None, timeout)?;
        Ok(client)
    }

    fn new(
        name: &str,
        root: &Path,
        writer: Box<dyn Write + Send>,
        settings: Value,
        sink: Sink,
    ) -> Client {
        Client {
            inner: Arc::new(Inner {
                name: name.to_owned(),
                root: root.to_path_buf(),
                writer: Mutex::new(Some(writer)),
                next: AtomicI64::new(1),
                pending: Mutex::default(),
                caps: OnceLock::new(),
                encoding: OnceLock::new(),
                settings: Mutex::new(settings),
                sink,
                alive: AtomicBool::new(true),
                stopping: AtomicBool::new(false),
                child: Mutex::new(None),
                log: Mutex::default(),
            }),
        }
    }

    /// Read what the server sends, on a thread of its own. The thread
    /// holds the client weakly: it ends when the server's output does.
    fn read_from(&self, reader: Box<dyn Read + Send>) -> Result<(), Error> {
        let weak = Arc::downgrade(&self.inner);
        thread::Builder::new()
            .name(format!("lsp-{}", self.inner.name))
            .spawn(move || {
                let mut r = BufReader::new(reader);
                let why = loop {
                    match rpc::read(&mut r) {
                        Ok(Some(msg)) => match weak.upgrade() {
                            Some(inner) => inner.dispatch(msg),
                            None => return,
                        },
                        Ok(None) => break None,
                        Err(e) => break Some(e),
                    }
                };
                let Some(inner) = weak.upgrade() else { return };
                if let Some(e) = why {
                    inner.note(format!("monk: {e}"));
                }
                inner.gone();
                if inner.stopping.load(Ordering::SeqCst) {
                    return;
                }
                // Give the process a moment to finish exiting.
                let mut code = None;
                let until = Instant::now() + Duration::from_secs(2);
                while Instant::now() < until {
                    let status = lock(&inner.child).as_mut().map(Child::try_wait);
                    match status {
                        Some(Ok(Some(s))) => {
                            code = s.code();
                            break;
                        }
                        Some(Ok(None)) => thread::sleep(Duration::from_millis(20)),
                        _ => break,
                    }
                }
                (inner.sink)(Event::Exited { code });
            })?;
        Ok(())
    }

    fn initialize(&self, init_options: Option<Value>, timeout: Duration) -> Result<(), Error> {
        let root = &self.inner.root;
        let root_uri = uri::from_path(root);
        let mut params = json!({
            "processId": std::process::id(),
            "clientInfo": { "name": "Monk", "version": env!("CARGO_PKG_VERSION") },
            "rootUri": root_uri.as_str(),
            "rootPath": root.display().to_string(),
            "workspaceFolders": [{ "uri": root_uri.as_str(), "name": folder_name(root) }],
            "capabilities": client_capabilities(),
        });
        if let Some(init) = init_options {
            params["initializationOptions"] = init;
        }
        let (tx, rx) = mpsc::channel();
        self.request_value(lsp_types::request::Initialize::METHOD, params, move |r| {
            let _ = tx.send(r);
        });
        let value = rx
            .recv_timeout(timeout)
            .map_err(|_| Error::Timeout(timeout))??;
        let result: InitializeResult = serde_json::from_value(value)
            .map_err(|e| Error::Protocol(format!("a bad initialize result: {e}")))?;
        let enc = Encoding::from_kind(result.capabilities.position_encoding.as_ref());
        let _ = self.inner.encoding.set(enc);
        let _ = self.inner.caps.set(result.capabilities);
        self.notify_value(lsp_types::notification::Initialized::METHOD, json!({}))?;
        let settings = lock(&self.inner.settings).clone();
        if settings.as_object().is_some_and(|o| !o.is_empty()) {
            self.notify_value(
                lsp_types::notification::DidChangeConfiguration::METHOD,
                json!({ "settings": settings }),
            )?;
        }
        Ok(())
    }

    /// Its name.
    pub fn name(&self) -> &str {
        &self.inner.name
    }

    /// The folder it serves.
    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    /// It is still running.
    pub fn is_alive(&self) -> bool {
        self.inner.alive.load(Ordering::SeqCst)
    }

    /// What it said it can do.
    pub fn capabilities(&self) -> &ServerCapabilities {
        static NONE: OnceLock<ServerCapabilities> = OnceLock::new();
        self.inner
            .caps
            .get()
            .unwrap_or_else(|| NONE.get_or_init(ServerCapabilities::default))
    }

    /// How positions count.
    pub fn encoding(&self) -> Encoding {
        self.inner.encoding.get().copied().unwrap_or_default()
    }

    /// Its last [`LOG_LINES`] lines of log.
    pub fn log(&self) -> Vec<String> {
        lock(&self.inner.log).iter().cloned().collect()
    }

    /// Send a request; `done` gets the answer (on the reader thread). The
    /// id returned can cancel it.
    pub fn request<R: lsp_types::request::Request>(
        &self,
        params: R::Params,
        done: impl FnOnce(Result<R::Result, Error>) + Send + 'static,
    ) -> i64 {
        let params = serde_json::to_value(params).unwrap_or(Value::Null);
        self.request_value(R::METHOD, params, move |r| {
            done(r.and_then(|v| {
                serde_json::from_value(v)
                    .map_err(|e| Error::Protocol(format!("a bad answer to {}: {e}", R::METHOD)))
            }));
        })
    }

    /// [`Client::request`], waiting at most `timeout` for the answer.
    pub fn request_wait<R: lsp_types::request::Request>(
        &self,
        params: R::Params,
        timeout: Duration,
    ) -> Result<R::Result, Error> {
        let (tx, rx) = mpsc::channel();
        let id = self.request::<R>(params, move |r| {
            let _ = tx.send(r);
        });
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(_) => {
                self.cancel(id);
                Err(Error::Timeout(timeout))
            }
        }
    }

    /// Send a request by method name.
    pub fn request_value(
        &self,
        method: &str,
        params: Value,
        done: impl FnOnce(Result<Value, Error>) + Send + 'static,
    ) -> i64 {
        let id = self.inner.next.fetch_add(1, Ordering::SeqCst);
        lock(&self.inner.pending).insert(id, Box::new(done));
        let sent = self.inner.send(&Message::Request(Request {
            id: Id::Num(id),
            method: method.to_owned(),
            params,
        }));
        if let Err(e) = sent {
            let cb = lock(&self.inner.pending).remove(&id);
            if let Some(cb) = cb {
                cb(Err(e));
            }
        }
        id
    }

    /// Give up on a request: its callback is dropped, the server told.
    pub fn cancel(&self, id: i64) {
        if lock(&self.inner.pending).remove(&id).is_some() {
            let _ = self.notify_value(lsp_types::notification::Cancel::METHOD, json!({ "id": id }));
        }
    }

    /// Send a notification.
    pub fn notify<N: lsp_types::notification::Notification>(
        &self,
        params: N::Params,
    ) -> Result<(), Error> {
        let params = serde_json::to_value(params).unwrap_or(Value::Null);
        self.notify_value(N::METHOD, params)
    }

    /// Send a notification by method name.
    pub fn notify_value(&self, method: &str, params: Value) -> Result<(), Error> {
        self.inner.send(&Message::Notification(Notification {
            method: method.to_owned(),
            params,
        }))
    }

    /// New settings: kept for `workspace/configuration`, and sent.
    pub fn set_settings(&self, settings: Value) -> Result<(), Error> {
        *lock(&self.inner.settings) = settings.clone();
        self.notify_value(
            lsp_types::notification::DidChangeConfiguration::METHOD,
            json!({ "settings": settings }),
        )
    }

    fn sync_kind(&self) -> TextDocumentSyncKind {
        match &self.capabilities().text_document_sync {
            Some(TextDocumentSyncCapability::Kind(k)) => *k,
            Some(TextDocumentSyncCapability::Options(o)) => {
                o.change.unwrap_or(TextDocumentSyncKind::NONE)
            }
            None => TextDocumentSyncKind::NONE,
        }
    }

    fn save_includes_text(&self) -> bool {
        match &self.capabilities().text_document_sync {
            Some(TextDocumentSyncCapability::Options(o)) => match &o.save {
                Some(lsp_types::TextDocumentSyncSaveOptions::SaveOptions(s)) => {
                    s.include_text.unwrap_or(false)
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// The editor opened `uri`, holding `text`.
    pub fn did_open(
        &self,
        uri: &Uri,
        language: &str,
        version: i32,
        text: &str,
    ) -> Result<(), Error> {
        self.notify_value(
            lsp_types::notification::DidOpenTextDocument::METHOD,
            json!({ "textDocument": {
                "uri": uri.as_str(), "languageId": language, "version": version, "text": text,
            } }),
        )
    }

    /// The text of `uri` changed from `before` to `after` by `splices`
    /// (against `before`): sent as those changes, or whole, as the server
    /// asked.
    pub fn did_change(
        &self,
        uri: &Uri,
        version: i32,
        before: &str,
        splices: &[Splice],
        after: &str,
    ) -> Result<(), Error> {
        let changes = match self.sync_kind() {
            TextDocumentSyncKind::INCREMENTAL => {
                serde_json::to_value(content_changes(before, splices, self.encoding()))
                    .unwrap_or(Value::Null)
            }
            TextDocumentSyncKind::FULL => json!([{ "text": after }]),
            _ => return Ok(()),
        };
        self.notify_value(
            lsp_types::notification::DidChangeTextDocument::METHOD,
            json!({
                "textDocument": { "uri": uri.as_str(), "version": version },
                "contentChanges": changes,
            }),
        )
    }

    /// `uri` was saved, holding `text`.
    pub fn did_save(&self, uri: &Uri, text: &str) -> Result<(), Error> {
        let mut params = json!({ "textDocument": { "uri": uri.as_str() } });
        if self.save_includes_text() {
            params["text"] = text.into();
        }
        self.notify_value(lsp_types::notification::DidSaveTextDocument::METHOD, params)
    }

    /// The editor closed `uri`.
    pub fn did_close(&self, uri: &Uri) -> Result<(), Error> {
        self.notify_value(
            lsp_types::notification::DidCloseTextDocument::METHOD,
            json!({ "textDocument": { "uri": uri.as_str() } }),
        )
    }

    /// Stop it: `shutdown` (waiting up to `grace`), `exit`, then its whole
    /// process group if it is still there. Blocks for up to about twice
    /// `grace`; call it off the UI thread.
    pub fn stop(&self, grace: Duration) {
        if self.inner.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.is_alive() {
            let _ = self.request_wait::<lsp_types::request::Shutdown>((), grace);
            let _ = self.notify::<lsp_types::notification::Exit>(());
        }
        *lock(&self.inner.writer) = None;
        let until = Instant::now() + grace;
        loop {
            let exited = match lock(&self.inner.child).as_mut() {
                Some(c) => matches!(c.try_wait(), Ok(Some(_))),
                None => true,
            };
            if exited || Instant::now() >= until {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        self.inner.kill();
        self.inner.gone();
    }

    /// The id of its process, if it is a child of this one.
    pub fn pid(&self) -> Option<u32> {
        lock(&self.inner.child).as_ref().map(Child::id)
    }
}
