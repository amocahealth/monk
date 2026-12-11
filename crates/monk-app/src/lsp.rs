//! Language servers for one window's folder (docs/adr/0027): which server
//! serves a file, starting it (only in a folder the user trusted),
//! keeping it told of the open files and their edits, and turning what it
//! sends into what the editor draws, in byte offsets.
//!
//! A server is found, per language: the user's `code.toml`, then (from
//! milestone 4) an installed extension, then a known program on `PATH`
//! (`monk_lsp::servers`). One runs per server and root folder (the
//! nearest `Cargo.toml`, `go.mod`, ... or the folder itself).
//!
//! Servers answer on their own threads. [`Lsp`] is shared across threads;
//! its methods return at once, and answers come to the callback given.
//! Anything the user should see now (new problems, a server's progress,
//! a message, an edit a server asks for) is announced through the
//! [`Notify`] given at start. The state lock is never held while writing
//! to a server, so a server blocked writing to Monk cannot stall it.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread;
use std::time::Duration;

use monk_lsp::types::request::{
    CodeActionRequest, CodeActionResolveRequest, Completion as CompletionRequest, ExecuteCommand,
    Formatting, GotoDefinition, HoverRequest, References, Rename, ResolveCompletionItem,
};
use monk_lsp::types::{
    CodeActionContext, CodeActionOrCommand, CodeActionParams, CompletionContext, CompletionItem,
    CompletionItemKind, CompletionParams, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, DiagnosticSeverity, DocumentChanges, DocumentFormattingParams,
    Documentation, ExecuteCommandParams, FormattingOptions, GotoDefinitionParams,
    GotoDefinitionResponse, HoverContents, HoverParams, InsertTextFormat, Location, MarkedString,
    MessageType, OneOf, PublishDiagnosticsParams, ReferenceContext, ReferenceParams, RenameParams,
    TextDocumentIdentifier, TextDocumentPositionParams, TextEdit, Uri, WorkspaceEdit,
};
use monk_lsp::{Client, Encoding, Event, LineIndex, Progress, Reply, Sink, Spec, Splice, servers};

use crate::code::CodeSettings;
use crate::grep::{FileChange, FileHits, LineHit};
use crate::project::Trust;
use crate::{App, AppError};

/// How long a server may take to start and answer `initialize`.
const START_TIMEOUT: Duration = Duration::from_secs(60);

/// A crashed server is started again this many times, waiting longer each
/// time, then left stopped.
const RESTARTS: u32 = 3;

/// Files larger than this are not read to place a location or a problem.
const MAX_READ: u64 = 8 * 1024 * 1024;

/// How the UI is told something changed. Called on any thread.
pub type Notify = Arc<dyn Fn(Update) + Send + Sync>;

/// What changed, for the UI.
#[derive(Debug)]
pub enum Update {
    /// Problems were reported.
    Problems,
    /// A server started, stopped, or reported progress; or the folder's
    /// trust was asked for.
    Status,
    /// A message from a server.
    Message {
        /// An error (else information).
        error: bool,
        /// The text.
        text: String,
    },
    /// A server asks for an edit across files, after a command it ran:
    /// show it for review, then answer.
    Edit {
        /// What it is.
        label: Option<String>,
        /// The edit, file by file.
        edits: Vec<FileEdits>,
        /// The answer to send the server.
        reply: Reply,
    },
}

/// How bad a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// An error.
    Error,
    /// A warning.
    Warning,
    /// Information.
    Info,
    /// A hint.
    Hint,
}

impl Severity {
    /// Its name, as a CSS class too.
    pub fn name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
            Severity::Hint => "hint",
        }
    }
}

/// A problem a server reported in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where it starts, in bytes.
    pub from: usize,
    /// Where it ends.
    pub to: usize,
    /// 1-based line.
    pub line: usize,
    /// 1-based column, in characters.
    pub column: usize,
    /// How bad it is.
    pub severity: Severity,
    /// What it is.
    pub message: String,
    /// Who found it (`rustc`, `clippy`).
    pub source: Option<String>,
}

/// A replacement in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextChange {
    /// Where it starts.
    pub from: usize,
    /// Where it ends.
    pub to: usize,
    /// The new text.
    pub text: String,
}

/// One file's part of an edit across files, in bytes of `base`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdits {
    /// Folder-relative path.
    pub path: String,
    /// The text the edits were placed in.
    pub base: String,
    /// The edits, sorted, apart.
    pub edits: Vec<TextChange>,
}

/// A place in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The absolute path.
    pub abs: PathBuf,
    /// Folder-relative, when it is inside the folder.
    pub path: Option<String>,
    /// Its bytes.
    pub from: usize,
    /// Its end.
    pub to: usize,
    /// 1-based line.
    pub line: usize,
    /// 1-based column, in characters.
    pub column: usize,
}

/// A completion offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    /// What the list shows.
    pub label: String,
    /// More about it (a type, a signature).
    pub detail: Option<String>,
    /// Its kind, short (`fn`, `struct`, `var`).
    pub kind: Option<&'static str>,
    /// What typing is matched against.
    pub filter: String,
    /// Its place in the list before typing.
    pub sort: String,
    /// The replaced text starts here (bytes, in the text the list was
    /// asked for) ...
    pub from: usize,
    /// ... and ends this many bytes after the caret.
    pub tail: usize,
    /// The text, or snippet, inserted.
    pub insert: String,
    /// `insert` is a snippet (`$1`, `${1:x}`, `$0`).
    pub snippet: bool,
    /// Edits elsewhere (an import), in bytes of the text when given.
    pub extra: Vec<TextChange>,
    /// Its documentation, as Markdown.
    pub doc: Option<String>,
    /// It is deprecated.
    pub deprecated: bool,
    /// The server wants it selected first.
    pub preselect: bool,
    /// The server's item, to resolve it.
    raw: Option<CompletionItem>,
}

impl Completion {
    /// The server can tell more about it (an import, its documentation)
    /// on [`Lsp::resolve`].
    pub fn resolvable(&self) -> bool {
        self.raw.is_some()
    }
}

/// The completions at a place.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completions {
    /// The items.
    pub items: Vec<Completion>,
    /// The list is not complete: ask again as typing goes on.
    pub incomplete: bool,
    /// The caret when they were asked for.
    pub at: usize,
}

/// A hover: Markdown about the thing under a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hover {
    /// The text, as Markdown.
    pub markdown: String,
    /// The bytes it is about, if the server said.
    pub range: Option<(usize, usize)>,
}

/// A code action offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    /// What it does.
    pub title: String,
    /// Its kind (`quickfix`, `refactor.extract`).
    pub kind: Option<String>,
    /// The server's preferred fix.
    pub preferred: bool,
    raw: CodeActionOrCommand,
}

/// A server's state, for the status bar and the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatus {
    /// Its name.
    pub name: String,
    /// The folder it serves.
    pub root: PathBuf,
    /// Where it is.
    pub state: ServerState,
}

/// Where a server is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerState {
    /// Starting.
    Starting,
    /// Running; with what it is busy with, if anything
    /// (`Indexing 12/240 40%`).
    Running(Option<String>),
    /// Not running, and why.
    Stopped(String),
}

type Key = (String, PathBuf);

enum Slot {
    Starting,
    Running(Client),
    Crashed { times: u32 },
    Failed(String),
}

struct Doc {
    uri: Uri,
    abs: PathBuf,
    language: String,
    version: i32,
    text: String,
    key: Option<Key>,
}

/// How a server is started; tests connect to a fake one.
pub type Starter = Arc<dyn Fn(&Spec, &Path, Sink) -> Result<Client, monk_lsp::Error> + Send + Sync>;

struct State {
    settings: CodeSettings,
    servers: HashMap<Key, Slot>,
    specs: HashMap<Key, Spec>,
    logs: HashMap<Key, Vec<String>>,
    crashes: HashMap<Key, u32>,
    docs: HashMap<String, Doc>,
    problems: BTreeMap<String, Vec<Problem>>,
    progress: BTreeMap<(Key, String), Progress>,
    trusted: bool,
    restricted: bool,
    ask: Option<String>,
    closed: bool,
}

struct Shared {
    root: PathBuf,
    config: PathBuf,
    path: Option<OsString>,
    notify: Notify,
    starter: Starter,
    state: Mutex<State>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        // The window closed: its servers shut down (without it waiting).
        let st = self.state.get_mut().unwrap_or_else(|e| e.into_inner());
        st.closed = true;
        let clients = st
            .servers
            .drain()
            .filter_map(|(_, s)| match s {
                Slot::Running(c) => Some(c),
                _ => None,
            })
            .collect();
        stop_in_background(clients);
    }
}

/// The language servers of one window.
#[derive(Clone)]
pub struct Lsp {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Lsp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lsp")
            .field("root", &self.shared.root)
            .finish_non_exhaustive()
    }
}

/// How a server is normally started: its program, as a child process.
pub fn spawn_starter() -> Starter {
    Arc::new(|spec, root, sink| Client::spawn(spec, root, sink, START_TIMEOUT))
}

/// The kind of a completion, short.
fn kind_name(k: CompletionItemKind) -> &'static str {
    match k {
        CompletionItemKind::METHOD => "method",
        CompletionItemKind::FUNCTION | CompletionItemKind::CONSTRUCTOR => "fn",
        CompletionItemKind::FIELD | CompletionItemKind::PROPERTY => "field",
        CompletionItemKind::VARIABLE => "var",
        CompletionItemKind::CLASS | CompletionItemKind::STRUCT => "struct",
        CompletionItemKind::INTERFACE => "trait",
        CompletionItemKind::MODULE => "mod",
        CompletionItemKind::UNIT | CompletionItemKind::VALUE => "value",
        CompletionItemKind::ENUM => "enum",
        CompletionItemKind::ENUM_MEMBER => "variant",
        CompletionItemKind::KEYWORD => "keyword",
        CompletionItemKind::SNIPPET => "snippet",
        CompletionItemKind::CONSTANT => "const",
        CompletionItemKind::TYPE_PARAMETER => "type",
        CompletionItemKind::FILE | CompletionItemKind::FOLDER => "file",
        CompletionItemKind::REFERENCE => "ref",
        CompletionItemKind::OPERATOR => "op",
        CompletionItemKind::EVENT => "event",
        CompletionItemKind::COLOR => "color",
        _ => "text",
    }
}

fn documentation(d: &Documentation) -> String {
    match d {
        Documentation::String(s) => s.clone(),
        Documentation::MarkupContent(m) => m.value.clone(),
    }
}

fn marked(m: &MarkedString) -> String {
    match m {
        MarkedString::String(s) => s.clone(),
        MarkedString::LanguageString(l) => format!("```{}\n{}\n```", l.language, l.value),
    }
}

/// `edits` (sorted or not) as sorted, non-overlapping byte changes of
/// `text`. Overlapping edits are refused, as the protocol does.
fn to_changes(text: &str, enc: Encoding, edits: &[TextEdit]) -> Option<Vec<TextChange>> {
    let index = LineIndex::new(text, enc);
    let mut out: Vec<TextChange> = edits
        .iter()
        .map(|e| {
            let (from, to) = index.bytes(e.range);
            TextChange {
                from,
                to,
                text: e.new_text.clone(),
            }
        })
        .collect();
    out.sort_by_key(|c| (c.from, c.to));
    for w in out.windows(2) {
        if w[1].from < w[0].to {
            return None;
        }
    }
    Some(out)
}

/// `text` with `changes` (sorted, apart) applied.
pub fn apply(text: &str, changes: &[TextChange]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for c in changes {
        out.push_str(&text[at..c.from]);
        out.push_str(&c.text);
        at = c.to;
    }
    out.push_str(&text[at..]);
    out
}

/// Where byte `pos` of the text before `splices` is after them. `after`:
/// text inserted exactly at `pos` ends up before it (a problem's start
/// moves right when typing before it; its end stays when typing after).
fn map_pos(pos: usize, splices: &[Splice], after: bool) -> usize {
    let mut delta: isize = 0;
    for s in splices {
        let insertion = s.from == s.to;
        if pos < s.from || (pos == s.from && insertion && !after) {
            break;
        }
        let start = s.from.saturating_add_signed(delta);
        if pos == s.from && insertion {
            return start + s.insert.len();
        }
        if pos < s.to {
            return if after { start + s.insert.len() } else { start };
        }
        if pos == s.to {
            return start + s.insert.len();
        }
        delta += s.insert.len() as isize - (s.to - s.from) as isize;
    }
    pos.saturating_add_signed(delta)
}

fn line_col(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..at].matches('\n').count() + 1;
    let column = text.get(start..at).map_or(0, |s| s.chars().count()) + 1;
    (line, column)
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_READ {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

impl Lsp {
    /// The servers for the folder `root`, with settings and the trust list
    /// in the config folder `config`.
    pub fn new(root: &Path, config: &Path, notify: Notify) -> Lsp {
        Lsp::with(
            root,
            config,
            std::env::var_os("PATH"),
            spawn_starter(),
            notify,
        )
    }

    /// [`Lsp::new`] with the `PATH` to find servers on and how to start
    /// them given.
    pub fn with(
        root: &Path,
        config: &Path,
        path: Option<OsString>,
        starter: Starter,
        notify: Notify,
    ) -> Lsp {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let trusted = Trust::new(config).is_trusted(&root);
        Lsp {
            shared: Arc::new(Shared {
                root,
                config: config.to_path_buf(),
                path,
                notify,
                starter,
                state: Mutex::new(State {
                    settings: CodeSettings::load(config),
                    servers: HashMap::new(),
                    specs: HashMap::new(),
                    logs: HashMap::new(),
                    crashes: HashMap::new(),
                    docs: HashMap::new(),
                    problems: BTreeMap::new(),
                    progress: BTreeMap::new(),
                    trusted,
                    restricted: false,
                    ask: None,
                    closed: false,
                }),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn tell(&self, u: Update) {
        (self.shared.notify)(u);
    }

    /// The folder the servers serve.
    pub fn root(&self) -> &Path {
        &self.shared.root
    }

    /// How to start the server for `language`, serving `abs`, and the
    /// root folder it serves: `None` when there is none.
    fn spec_for(&self, st: &State, language: &str, abs: &Path) -> Option<(Spec, PathBuf)> {
        if !st.settings.servers_enabled {
            return None;
        }
        let setting = st.settings.server(language);
        if setting.disabled {
            return None;
        }
        let path = self.shared.path.as_ref();
        let known = servers::for_language(language);
        let (spec, roots) = match &setting.command {
            Some(cmd) => {
                let program = servers::find_program(cmd, path)?;
                let k = servers::for_language(language)
                    .find(|k| Path::new(cmd).file_name().is_some_and(|n| n == k.program));
                let name = k.map_or_else(
                    || {
                        Path::new(cmd)
                            .file_name()
                            .map_or(cmd.clone(), |n| n.to_string_lossy().into_owned())
                    },
                    |k| k.name.to_owned(),
                );
                let spec = Spec {
                    name,
                    program,
                    args: setting.args.clone(),
                    settings: setting.settings_json(),
                    init_section: k.and_then(|k| k.section).map(str::to_owned),
                };
                (spec, k.map_or(&[][..], |k| k.roots))
            }
            None => {
                let mut found = None;
                for k in known {
                    if let Some(program) = servers::find_program(k.program, path) {
                        found = Some((
                            Spec {
                                name: k.name.to_owned(),
                                program,
                                args: k.args.iter().map(|a| (*a).to_owned()).collect(),
                                settings: setting.settings_json(),
                                init_section: k.section.map(str::to_owned),
                            },
                            k.roots,
                        ));
                        break;
                    }
                }
                found?
            }
        };
        let root = servers::root_for(abs, &self.shared.root, roots);
        Some((spec, root))
    }

    /// A code file is shown in the editor, holding `text` (folder-relative
    /// `path`, editor `language` id). Starts its server if it needs one,
    /// or asks for trust; tells the server the file's text.
    pub fn opened(&self, path: &str, language: &str, text: &str) {
        let abs = self.shared.root.join(path);
        let mut send: Option<(Client, Uri, String, i32, Option<String>)> = None;
        let mut status = false;
        {
            let mut st = self.state();
            if st.closed {
                return;
            }
            if let Some(doc) = st.docs.get_mut(path) {
                if doc.text == text {
                    return;
                }
                // Changed while not shown: send it whole.
                let before = std::mem::replace(&mut doc.text, text.to_owned());
                doc.version += 1;
                let (uri, version, key) = (doc.uri.clone(), doc.version, doc.key.clone());
                if let Some(Slot::Running(c)) = key.as_ref().and_then(|k| st.servers.get(k)) {
                    send = Some((c.clone(), uri, before, version, None));
                }
            } else {
                let found = self.spec_for(&st, language, &abs);
                let key = found.as_ref().map(|(s, r)| (s.name.clone(), r.clone()));
                st.docs.insert(
                    path.to_owned(),
                    Doc {
                        uri: monk_lsp::uri::from_path(&abs),
                        abs: abs.clone(),
                        language: language.to_owned(),
                        version: 1,
                        text: text.to_owned(),
                        key: key.clone(),
                    },
                );
                if let Some((spec, root)) = found {
                    let key = (spec.name.clone(), root.clone());
                    st.specs.entry(key.clone()).or_insert(spec.clone());
                    if !st.trusted {
                        if !st.restricted && st.ask.is_none() {
                            st.ask = Some(spec.name.clone());
                            status = true;
                        }
                    } else {
                        match st.servers.get(&key) {
                            Some(Slot::Running(c)) => {
                                send = Some((
                                    c.clone(),
                                    monk_lsp::uri::from_path(&abs),
                                    String::new(),
                                    1,
                                    Some(language.to_owned()),
                                ));
                            }
                            Some(_) => {}
                            None => {
                                st.servers.insert(key.clone(), Slot::Starting);
                                drop(st);
                                self.start(key, spec);
                                status = true;
                            }
                        }
                    }
                }
            }
        }
        if let Some((c, uri, before, version, lang)) = send {
            let _ = match lang {
                Some(lang) => c.did_open(&uri, &lang, version, text),
                None => c.did_change(
                    &uri,
                    version,
                    &before,
                    &[Splice {
                        from: 0,
                        to: before.len(),
                        insert: text.to_owned(),
                    }],
                    text,
                ),
            };
        }
        if status {
            self.tell(Update::Status);
        }
    }

    /// Start the server `key` on a thread; open the files it serves.
    fn start(&self, key: Key, spec: Spec) {
        let weak = Arc::downgrade(&self.shared);
        let sink = sink(weak.clone(), key.clone());
        let starter = self.shared.starter.clone();
        let k = key.clone();
        let spawned = thread::Builder::new()
            .name(format!("lsp-start-{}", spec.name))
            .spawn(move || {
                let result = starter(&spec, &k.1, sink);
                let Some(shared) = weak.upgrade() else {
                    if let Ok(c) = result {
                        c.stop(Duration::from_secs(1));
                    }
                    return;
                };
                Lsp { shared }.started(k, result);
            });
        if let Err(e) = spawned {
            self.state()
                .servers
                .insert(key, Slot::Failed(format!("cannot start a thread: {e}")));
        }
    }

    fn started(&self, key: Key, result: Result<Client, monk_lsp::Error>) {
        let mut open = Vec::new();
        let mut message = None;
        let client = {
            let mut st = self.state();
            match result {
                Ok(c) if !st.closed => {
                    st.servers.insert(key.clone(), Slot::Running(c.clone()));
                    for doc in st.docs.values().filter(|d| d.key.as_ref() == Some(&key)) {
                        open.push((
                            doc.uri.clone(),
                            doc.language.clone(),
                            doc.version,
                            doc.text.clone(),
                        ));
                    }
                    Some(c)
                }
                Ok(c) => {
                    drop(st);
                    c.stop(Duration::from_secs(1));
                    return;
                }
                Err(e) => {
                    message = Some(format!("{} did not start: {e}", key.0));
                    st.servers.insert(key.clone(), Slot::Failed(e.to_string()));
                    None
                }
            }
        };
        if let Some(c) = client {
            for (uri, lang, version, text) in open {
                let _ = c.did_open(&uri, &lang, version, &text);
            }
        }
        if let Some(text) = message {
            self.tell(Update::Message { error: true, text });
        }
        self.tell(Update::Status);
    }

    /// The text of an open file changed from what it was to `after`, by
    /// `splices` (against the text before).
    pub fn changed(&self, path: &str, splices: &[Splice], after: &str) {
        let send = {
            let mut st = self.state();
            let Some(doc) = st.docs.get_mut(path) else {
                return;
            };
            let before = std::mem::replace(&mut doc.text, after.to_owned());
            doc.version += 1;
            let (uri, version, key) = (doc.uri.clone(), doc.version, doc.key.clone());
            // Problems move with the text until new ones come.
            if let Some(list) = st.problems.get_mut(path) {
                for p in list.iter_mut() {
                    p.from = map_pos(p.from, splices, true);
                    p.to = map_pos(p.to, splices, false).max(p.from);
                    (p.line, p.column) = line_col(after, p.from);
                }
            }
            match key.as_ref().and_then(|k| st.servers.get(k)) {
                Some(Slot::Running(c)) => Some((c.clone(), uri, version, before)),
                _ => None,
            }
        };
        if let Some((c, uri, version, before)) = send {
            let _ = c.did_change(&uri, version, &before, splices, after);
        }
    }

    /// An open file was saved.
    pub fn saved(&self, path: &str) {
        let send = {
            let st = self.state();
            st.docs.get(path).and_then(|doc| {
                match doc.key.as_ref().and_then(|k| st.servers.get(k)) {
                    Some(Slot::Running(c)) => Some((c.clone(), doc.uri.clone(), doc.text.clone())),
                    _ => None,
                }
            })
        };
        if let Some((c, uri, text)) = send {
            let _ = c.did_save(&uri, &text);
        }
    }

    /// A file was closed (or deleted): its server is told, its problems
    /// dropped.
    pub fn closed(&self, path: &str) {
        let send = {
            let mut st = self.state();
            st.problems.remove(path);
            let doc = st.docs.remove(path);
            doc.and_then(
                |doc| match doc.key.as_ref().and_then(|k| st.servers.get(k)) {
                    Some(Slot::Running(c)) => Some((c.clone(), doc.uri)),
                    _ => None,
                },
            )
        };
        if let Some((c, uri)) = send {
            let _ = c.did_close(&uri);
        }
    }

    /// A file changed on disk (not by the editor showing it): a server
    /// that has it open gets the new text.
    pub fn reread(&self, path: &str) {
        let abs = self.shared.root.join(path);
        let language = {
            let st = self.state();
            match st.docs.get(path) {
                Some(d) => d.language.clone(),
                None => return,
            }
        };
        match read_small(&abs) {
            Some(text) => self.opened(path, &language, &text),
            None => self.closed(path),
        }
    }

    /// The characters that ask the server of `path` for completions
    /// (`.`, `::`'s `:`).
    pub fn triggers(&self, path: &str) -> Vec<String> {
        self.serving(path)
            .and_then(|(c, ..)| {
                c.capabilities()
                    .completion_provider
                    .as_ref()
                    .and_then(|p| p.trigger_characters.clone())
            })
            .unwrap_or_default()
    }

    // Trust.

    /// The server waiting for the user to trust the folder, if any.
    pub fn trust_question(&self) -> Option<String> {
        self.state().ask.clone()
    }

    /// The folder is trusted.
    pub fn is_trusted(&self) -> bool {
        self.state().trusted
    }

    /// The user answered: trust the folder (kept in `trust.toml`, and the
    /// servers of the open files start), or not for this window.
    pub fn answer_trust(&self, trust: bool) -> Result<(), AppError> {
        if trust {
            Trust::new(&self.shared.config).set(&self.shared.root, true)?;
        }
        let starts: Vec<(Key, Spec)> = {
            let mut st = self.state();
            st.ask = None;
            st.trusted = trust;
            st.restricted = !trust;
            if !trust {
                Vec::new()
            } else {
                let keys: Vec<Key> = st.docs.values().filter_map(|d| d.key.clone()).collect();
                let mut out = Vec::new();
                for key in keys {
                    if st.servers.contains_key(&key) {
                        continue;
                    }
                    if let Some(spec) = st.specs.get(&key).cloned() {
                        st.servers.insert(key.clone(), Slot::Starting);
                        out.push((key, spec));
                    }
                }
                out
            }
        };
        for (key, spec) in starts {
            self.start(key, spec);
        }
        self.tell(Update::Status);
        Ok(())
    }

    /// The code settings changed (`code.toml`): servers are started again
    /// as the new settings say.
    pub fn reload_settings(&self) {
        let old: Vec<Client> = {
            let mut st = self.state();
            st.settings = CodeSettings::load(&self.shared.config);
            st.specs.clear();
            st.problems.clear();
            st.progress.clear();
            for doc in st.docs.values_mut() {
                doc.key = None;
            }
            st.servers
                .drain()
                .filter_map(|(_, s)| match s {
                    Slot::Running(c) => Some(c),
                    _ => None,
                })
                .collect()
        };
        stop_in_background(old);
        // Open every file again under the new settings.
        let docs: Vec<(String, String, String)> = {
            let mut st = self.state();
            st.docs
                .drain()
                .map(|(p, d)| (p, d.language, d.text))
                .collect()
        };
        for (path, language, text) in docs {
            self.opened(&path, &language, &text);
        }
        self.tell(Update::Problems);
        self.tell(Update::Status);
    }

    // What the UI shows.

    /// The problems in `path`, by place.
    pub fn problems(&self, path: &str) -> Vec<Problem> {
        self.state().problems.get(path).cloned().unwrap_or_default()
    }

    /// Every file's problems, by path.
    pub fn all_problems(&self) -> Vec<(String, Vec<Problem>)> {
        self.state()
            .problems
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// The servers and where they are.
    pub fn status(&self) -> Vec<ServerStatus> {
        let st = self.state();
        let mut out: Vec<ServerStatus> = st
            .servers
            .iter()
            .map(|(key, slot)| {
                let state = match slot {
                    Slot::Starting => ServerState::Starting,
                    Slot::Running(_) => {
                        let busy = st
                            .progress
                            .iter()
                            .filter(|((k, _), _)| k == key)
                            .map(|(_, p)| {
                                let mut s = p.title.clone();
                                if let Some(m) = &p.message {
                                    s = format!("{s} {m}").trim().to_owned();
                                }
                                if let Some(pc) = p.percentage {
                                    s = format!("{s} {pc}%");
                                }
                                s
                            })
                            .next_back();
                        ServerState::Running(busy)
                    }
                    Slot::Crashed { times } => {
                        ServerState::Stopped(format!("crashed ({times}), starting again"))
                    }
                    Slot::Failed(why) => ServerState::Stopped(why.clone()),
                };
                ServerStatus {
                    name: key.0.clone(),
                    root: key.1.clone(),
                    state,
                }
            })
            .collect();
        out.sort_by(|a, b| (&a.name, &a.root).cmp(&(&b.name, &b.root)));
        out
    }

    /// A server's log (its stderr and log messages), by name.
    pub fn log(&self, name: &str) -> Vec<String> {
        let st = self.state();
        let mut out = Vec::new();
        for (key, slot) in &st.servers {
            if key.0 != name {
                continue;
            }
            match slot {
                Slot::Running(c) => out.extend(c.log()),
                _ => out.extend(st.logs.get(key).cloned().unwrap_or_default()),
            }
        }
        out
    }

    /// The running server of an open file, its URI, its text and
    /// encoding.
    fn serving(&self, path: &str) -> Option<(Client, Uri, String, i32)> {
        let st = self.state();
        let doc = st.docs.get(path)?;
        match doc.key.as_ref().and_then(|k| st.servers.get(k)) {
            Some(Slot::Running(c)) => {
                Some((c.clone(), doc.uri.clone(), doc.text.clone(), doc.version))
            }
            _ => None,
        }
    }

    /// A server serves `path` now.
    pub fn serves(&self, path: &str) -> bool {
        self.serving(path).is_some()
    }

    /// The text of `abs`: the open file's, or the file on disk's.
    fn text_of(&self, abs: &Path) -> Option<String> {
        let open = {
            let st = self.state();
            st.docs
                .values()
                .find(|d| d.abs == abs)
                .map(|d| d.text.clone())
        };
        open.or_else(|| read_small(abs))
    }

    fn rel(&self, abs: &Path) -> Option<String> {
        let rel = abs.strip_prefix(&self.shared.root).ok()?;
        let s = rel.to_string_lossy().replace('\\', "/");
        (!s.is_empty()).then_some(s)
    }

    fn target(&self, loc: &Location, enc: Encoding) -> Option<Target> {
        let abs = monk_lsp::uri::to_path(&loc.uri)?;
        let text = self.text_of(&abs)?;
        let (from, to) = LineIndex::new(&text, enc).bytes(loc.range);
        let (line, column) = line_col(&text, from);
        Some(Target {
            path: self.rel(&abs),
            abs,
            from,
            to,
            line,
            column,
        })
    }

    /// Edits across files as [`FileEdits`] (files outside the folder are
    /// left out; the count of those is returned too).
    fn file_edits(&self, edit: &WorkspaceEdit, enc: Encoding) -> (Vec<FileEdits>, usize) {
        let mut pairs: Vec<(&Uri, Vec<TextEdit>)> = Vec::new();
        let mut outside = 0;
        if let Some(changes) = &edit.document_changes {
            match changes {
                DocumentChanges::Edits(list) => {
                    for e in list {
                        pairs.push((
                            &e.text_document.uri,
                            e.edits.iter().map(plain_edit).collect(),
                        ));
                    }
                }
                DocumentChanges::Operations(ops) => {
                    for op in ops {
                        if let monk_lsp::types::DocumentChangeOperation::Edit(e) = op {
                            pairs.push((
                                &e.text_document.uri,
                                e.edits.iter().map(plain_edit).collect(),
                            ));
                        } else {
                            // Creating, renaming or deleting files: not here.
                            outside += 1;
                        }
                    }
                }
            }
        } else if let Some(changes) = &edit.changes {
            for (uri, edits) in changes {
                pairs.push((uri, edits.clone()));
            }
        }
        let mut per: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();
        for (uri, edits) in pairs {
            match monk_lsp::uri::to_path(uri).and_then(|p| self.rel(&p)) {
                Some(rel) => per.entry(rel).or_default().extend(edits),
                None => outside += 1,
            }
        }
        let mut out = Vec::new();
        for (path, edits) in per {
            let abs = self.shared.root.join(&path);
            let Some(base) = self.text_of(&abs) else {
                outside += 1;
                continue;
            };
            match to_changes(&base, enc, &edits) {
                Some(edits) if !edits.is_empty() => out.push(FileEdits { path, base, edits }),
                Some(_) => {}
                None => outside += 1,
            }
        }
        (out, outside)
    }

    // Requests. Each answers through `done`, on another thread; nothing
    // (an empty answer) when no server serves the file.

    /// Completions at byte `at` of `path`; `trigger` is the character
    /// typed that asked for them, if one did.
    pub fn completion(
        &self,
        path: &str,
        at: usize,
        trigger: Option<char>,
        done: impl FnOnce(Completions) + Send + 'static,
    ) {
        let Some((c, uri, text, _)) = self.serving(path) else {
            return done(Completions::default());
        };
        let enc = c.encoding();
        let position = LineIndex::new(&text, enc).position(at);
        let resolvable = c
            .capabilities()
            .completion_provider
            .as_ref()
            .and_then(|p| p.resolve_provider)
            .unwrap_or(false);
        let params = CompletionParams {
            text_document_position: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: Some(CompletionContext {
                trigger_kind: if trigger.is_some() {
                    CompletionTriggerKind::TRIGGER_CHARACTER
                } else {
                    CompletionTriggerKind::INVOKED
                },
                trigger_character: trigger.map(String::from),
            }),
        };
        c.request::<CompletionRequest>(params, move |r| {
            let (items, incomplete) = match r {
                Ok(Some(CompletionResponse::Array(items))) => (items, false),
                Ok(Some(CompletionResponse::List(l))) => (l.items, l.is_incomplete),
                _ => (Vec::new(), false),
            };
            let index = LineIndex::new(&text, enc);
            let word = word_start(&text, at);
            let items = items
                .into_iter()
                .map(|item| completion(item, &index, &text, at, word, enc, resolvable))
                .collect();
            done(Completions {
                items,
                incomplete,
                at,
            });
        });
    }

    /// More about a completion: its documentation, and edits elsewhere
    /// (an import), in bytes of the file's text now.
    pub fn resolve(
        &self,
        path: &str,
        item: Completion,
        done: impl FnOnce(Completion) + Send + 'static,
    ) {
        let (Some((c, _, _, _)), Some(raw)) = (self.serving(path), item.raw.clone()) else {
            return done(item);
        };
        let this = self.clone();
        let path = path.to_owned();
        c.clone().request::<ResolveCompletionItem>(raw, move |r| {
            let Ok(resolved) = r else {
                return done(item);
            };
            let mut item = item;
            if let Some(d) = &resolved.documentation {
                item.doc = Some(documentation(d));
            }
            if item.detail.is_none() {
                item.detail = resolved.detail.clone();
            }
            if let Some(extra) = &resolved.additional_text_edits {
                let text = this
                    .serving(&path)
                    .map(|(_, _, t, _)| t)
                    .unwrap_or_default();
                if let Some(changes) = to_changes(&text, c.encoding(), extra) {
                    item.extra = changes;
                }
            }
            item.raw = None;
            done(item);
        });
    }

    /// What is under byte `at` of `path`.
    pub fn hover(&self, path: &str, at: usize, done: impl FnOnce(Option<Hover>) + Send + 'static) {
        let Some((c, uri, text, _)) = self.serving(path) else {
            return done(None);
        };
        let enc = c.encoding();
        let position = LineIndex::new(&text, enc).position(at);
        let params = HoverParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            work_done_progress_params: Default::default(),
        };
        c.request::<HoverRequest>(params, move |r| {
            let Ok(Some(h)) = r else {
                return done(None);
            };
            let markdown = match &h.contents {
                HoverContents::Scalar(m) => marked(m),
                HoverContents::Array(v) => v.iter().map(marked).collect::<Vec<_>>().join("\n\n"),
                HoverContents::Markup(m) => m.value.clone(),
            };
            if markdown.trim().is_empty() {
                return done(None);
            }
            let range = h.range.map(|r| LineIndex::new(&text, enc).bytes(r));
            done(Some(Hover { markdown, range }));
        });
    }

    /// Where the thing under byte `at` of `path` is defined.
    pub fn definition(
        &self,
        path: &str,
        at: usize,
        done: impl FnOnce(Vec<Target>) + Send + 'static,
    ) {
        let Some((c, uri, text, _)) = self.serving(path) else {
            return done(Vec::new());
        };
        let enc = c.encoding();
        let position = LineIndex::new(&text, enc).position(at);
        let params = GotoDefinitionParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        let this = self.clone();
        c.request::<GotoDefinition>(params, move |r| {
            let locations: Vec<Location> = match r {
                Ok(Some(GotoDefinitionResponse::Scalar(l))) => vec![l],
                Ok(Some(GotoDefinitionResponse::Array(v))) => v,
                Ok(Some(GotoDefinitionResponse::Link(v))) => v
                    .into_iter()
                    .map(|l| Location {
                        uri: l.target_uri,
                        range: l.target_selection_range,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            done(
                locations
                    .iter()
                    .filter_map(|l| this.target(l, enc))
                    .collect(),
            );
        });
    }

    /// Every use of the thing under byte `at` of `path`, as lines by file
    /// (those outside the folder are counted, not listed).
    pub fn references(
        &self,
        path: &str,
        at: usize,
        done: impl FnOnce(Vec<FileHits>, usize) + Send + 'static,
    ) {
        let Some((c, uri, text, _)) = self.serving(path) else {
            return done(Vec::new(), 0);
        };
        let enc = c.encoding();
        let position = LineIndex::new(&text, enc).position(at);
        let params = ReferenceParams {
            text_document_position: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: ReferenceContext {
                include_declaration: true,
            },
        };
        let this = self.clone();
        c.request::<References>(params, move |r| {
            let locations = r.ok().flatten().unwrap_or_default();
            let mut by_file: BTreeMap<String, Vec<Target>> = BTreeMap::new();
            let mut outside = 0;
            for l in &locations {
                match this.target(l, enc) {
                    Some(t) if t.path.is_some() => {
                        by_file
                            .entry(t.path.clone().unwrap_or_default())
                            .or_default()
                            .push(t);
                    }
                    _ => outside += 1,
                }
            }
            let mut out = Vec::new();
            for (path, mut targets) in by_file {
                targets.sort_by_key(|t| t.from);
                let text = this
                    .text_of(&this.shared.root.join(&path))
                    .unwrap_or_default();
                let lines = targets.iter().map(|t| hit_line(&text, t)).collect();
                out.push(FileHits { path, lines });
            }
            done(out, outside);
        });
    }

    /// Rename the thing under byte `at` of `path` to `new_name`: the edits
    /// across files, for review. Save every file first, so the server's
    /// text and the files on disk agree.
    pub fn rename(
        &self,
        path: &str,
        at: usize,
        new_name: &str,
        done: impl FnOnce(Result<Vec<FileEdits>, String>) + Send + 'static,
    ) {
        let Some((c, uri, text, _)) = self.serving(path) else {
            return done(Err("No language server serves this file.".into()));
        };
        let enc = c.encoding();
        let position = LineIndex::new(&text, enc).position(at);
        let params = RenameParams {
            text_document_position: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            new_name: new_name.to_owned(),
            work_done_progress_params: Default::default(),
        };
        let this = self.clone();
        c.request::<Rename>(params, move |r| match r {
            Ok(Some(edit)) => {
                let (edits, outside) = this.file_edits(&edit, enc);
                if outside > 0 {
                    done(Err(format!(
                        "The rename also changes {outside} file(s) outside this folder, which Monk does not edit."
                    )));
                } else if edits.is_empty() {
                    done(Err("Nothing to rename here.".into()));
                } else {
                    done(Ok(edits));
                }
            }
            Ok(None) => done(Err("Nothing to rename here.".into())),
            Err(e) => done(Err(e.to_string())),
        });
    }

    /// Format `path`: the edits, in bytes of its text now (none if the
    /// text changed while the server worked).
    pub fn format(
        &self,
        path: &str,
        tab_size: u32,
        spaces: bool,
        done: impl FnOnce(Result<Vec<TextChange>, String>) + Send + 'static,
    ) {
        let Some((c, uri, _, version)) = self.serving(path) else {
            return done(Err("No language server serves this file.".into()));
        };
        if c.capabilities().document_formatting_provider.is_none() {
            return done(Err(format!("{} does not format files.", c.name())));
        }
        let enc = c.encoding();
        let params = DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri },
            options: FormattingOptions {
                tab_size,
                insert_spaces: spaces,
                trim_trailing_whitespace: Some(true),
                insert_final_newline: Some(true),
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        };
        let this = self.clone();
        let path = path.to_owned();
        c.request::<Formatting>(params, move |r| match r {
            Ok(edits) => {
                let Some((_, _, text, now)) = this.serving(&path) else {
                    return done(Ok(Vec::new()));
                };
                if now != version {
                    return done(Ok(Vec::new()));
                }
                match to_changes(&text, enc, &edits.unwrap_or_default()) {
                    Some(changes) => done(Ok(changes)),
                    None => done(Err("The formatter's edits overlap.".into())),
                }
            }
            Err(e) => done(Err(e.to_string())),
        });
    }

    /// The code actions for bytes `from..to` of `path` (quick fixes for
    /// the problems there, refactorings).
    pub fn actions(
        &self,
        path: &str,
        from: usize,
        to: usize,
        done: impl FnOnce(Vec<Action>) + Send + 'static,
    ) {
        let Some((c, uri, text, _)) = self.serving(path) else {
            return done(Vec::new());
        };
        if c.capabilities().code_action_provider.is_none() {
            return done(Vec::new());
        }
        let enc = c.encoding();
        let index = LineIndex::new(&text, enc);
        let range = index.range(from, to);
        // The problems there, as the server sent them.
        let diagnostics = self
            .problems(path)
            .into_iter()
            .filter(|p| p.from <= to && p.to >= from)
            .map(|p| monk_lsp::types::Diagnostic {
                range: index.range(p.from, p.to),
                severity: Some(match p.severity {
                    Severity::Error => DiagnosticSeverity::ERROR,
                    Severity::Warning => DiagnosticSeverity::WARNING,
                    Severity::Info => DiagnosticSeverity::INFORMATION,
                    Severity::Hint => DiagnosticSeverity::HINT,
                }),
                source: p.source.clone(),
                message: p.message.clone(),
                ..Default::default()
            })
            .collect();
        let params = CodeActionParams {
            text_document: TextDocumentIdentifier { uri },
            range,
            context: CodeActionContext {
                diagnostics,
                only: None,
                trigger_kind: None,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        c.request::<CodeActionRequest>(params, move |r| {
            let list = r.ok().flatten().unwrap_or_default();
            let mut out: Vec<Action> = list
                .into_iter()
                .filter_map(|a| match &a {
                    CodeActionOrCommand::Command(cmd) => Some(Action {
                        title: cmd.title.clone(),
                        kind: None,
                        preferred: false,
                        raw: a,
                    }),
                    CodeActionOrCommand::CodeAction(ca) if ca.disabled.is_none() => Some(Action {
                        title: ca.title.clone(),
                        kind: ca.kind.as_ref().map(|k| k.as_str().to_owned()),
                        preferred: ca.is_preferred.unwrap_or(false),
                        raw: a,
                    }),
                    CodeActionOrCommand::CodeAction(_) => None,
                })
                .collect();
            out.sort_by_key(|a| !a.preferred);
            done(out);
        });
    }

    /// Run a code action: its edit, for review (resolved first if the
    /// server sends it later). An action that is a command runs on the
    /// server, which may then ask for an edit ([`Update::Edit`]).
    pub fn run_action(
        &self,
        path: &str,
        action: Action,
        done: impl FnOnce(Result<Vec<FileEdits>, String>) + Send + 'static,
    ) {
        let Some((c, _, _, _)) = self.serving(path) else {
            return done(Err("No language server serves this file.".into()));
        };
        let enc = c.encoding();
        let this = self.clone();
        let finish = move |edit: Option<WorkspaceEdit>,
                           command: Option<monk_lsp::types::Command>,
                           c: &Client| {
            if let Some(cmd) = command {
                c.request::<ExecuteCommand>(
                    ExecuteCommandParams {
                        command: cmd.command,
                        arguments: cmd.arguments.unwrap_or_default(),
                        work_done_progress_params: Default::default(),
                    },
                    |_| {},
                );
            }
            match edit {
                Some(edit) => {
                    let (edits, outside) = this.file_edits(&edit, enc);
                    if outside > 0 {
                        done(Err(format!(
                            "The action changes {outside} file(s) outside this folder, which Monk does not edit."
                        )));
                    } else {
                        done(Ok(edits));
                    }
                }
                None => done(Ok(Vec::new())),
            }
        };
        match action.raw {
            CodeActionOrCommand::Command(cmd) => finish(None, Some(cmd), &c),
            CodeActionOrCommand::CodeAction(ca) => {
                let resolvable = matches!(
                    &c.capabilities().code_action_provider,
                    Some(monk_lsp::types::CodeActionProviderCapability::Options(o))
                        if o.resolve_provider == Some(true)
                );
                if ca.edit.is_none() && resolvable {
                    let c2 = c.clone();
                    c.request::<CodeActionResolveRequest>(ca.clone(), move |r| {
                        let ca = r.unwrap_or(ca);
                        finish(ca.edit, ca.command, &c2);
                    });
                } else {
                    finish(ca.edit, ca.command, &c);
                }
            }
        }
    }

    /// Stop every server (waiting a moment for each to shut down). Call it
    /// off the UI thread when the window closes.
    pub fn stop_all(&self) {
        let clients: Vec<Client> = {
            let mut st = self.state();
            st.closed = true;
            st.servers
                .drain()
                .filter_map(|(_, s)| match s {
                    Slot::Running(c) => Some(c),
                    _ => None,
                })
                .collect()
        };
        let handles: Vec<_> = clients
            .into_iter()
            .map(|c| thread::spawn(move || c.stop(Duration::from_secs(2))))
            .collect();
        for h in handles {
            let _ = h.join();
        }
    }
}

fn stop_in_background(clients: Vec<Client>) {
    for c in clients {
        let _ = thread::Builder::new()
            .name("lsp-stop".into())
            .spawn(move || c.stop(Duration::from_secs(2)));
    }
}

fn plain_edit(e: &OneOf<TextEdit, monk_lsp::types::AnnotatedTextEdit>) -> TextEdit {
    match e {
        OneOf::Left(t) => t.clone(),
        OneOf::Right(a) => a.text_edit.clone(),
    }
}

/// Where the identifier before byte `at` starts.
fn word_start(text: &str, at: usize) -> usize {
    let at = at.min(text.len());
    text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
        .last()
        .map_or(at, |(i, _)| i)
}

fn completion(
    item: CompletionItem,
    index: &LineIndex<'_>,
    text: &str,
    at: usize,
    word: usize,
    enc: Encoding,
    resolvable: bool,
) -> Completion {
    let (from, tail, insert) = match &item.text_edit {
        Some(CompletionTextEdit::Edit(e)) => {
            let (a, b) = index.bytes(e.range);
            (a.min(at), b.saturating_sub(at), e.new_text.clone())
        }
        Some(CompletionTextEdit::InsertAndReplace(e)) => {
            let (a, b) = index.bytes(e.insert);
            (a.min(at), b.saturating_sub(at), e.new_text.clone())
        }
        None => (
            word,
            0,
            item.insert_text
                .clone()
                .unwrap_or_else(|| item.label.clone()),
        ),
    };
    let extra = item
        .additional_text_edits
        .as_ref()
        .and_then(|e| to_changes(text, enc, e))
        .unwrap_or_default();
    let detail = item
        .label_details
        .as_ref()
        .and_then(|d| d.detail.clone().or_else(|| d.description.clone()))
        .or_else(|| item.detail.clone());
    #[allow(deprecated)]
    let deprecated = item.deprecated.unwrap_or(false)
        || item
            .tags
            .as_ref()
            .is_some_and(|t| t.contains(&monk_lsp::types::CompletionItemTag::DEPRECATED));
    let needs_resolve =
        resolvable && (item.documentation.is_none() || item.additional_text_edits.is_none());
    Completion {
        filter: item
            .filter_text
            .clone()
            .unwrap_or_else(|| item.label.clone()),
        sort: item.sort_text.clone().unwrap_or_else(|| item.label.clone()),
        label: item.label.clone(),
        detail,
        kind: item.kind.map(kind_name),
        from,
        tail,
        insert,
        snippet: item.insert_text_format == Some(InsertTextFormat::SNIPPET),
        extra,
        doc: item.documentation.as_ref().map(documentation),
        deprecated,
        preselect: item.preselect.unwrap_or(false),
        raw: needs_resolve.then_some(item),
    }
}

/// A found line for the references list: the line, cut around the place.
fn hit_line(text: &str, t: &Target) -> LineHit {
    let start = text[..t.from.min(text.len())]
        .rfind('\n')
        .map_or(0, |i| i + 1);
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let line = &text[start..end];
    let (a, b) = (t.from - start, t.to.min(end) - start);
    let trimmed = line.trim_start();
    let cut = line.len() - trimmed.len();
    let shown: String = trimmed.chars().take(240).collect();
    let (a, b) = (a.saturating_sub(cut), b.saturating_sub(cut));
    let ranges = if b <= shown.len() && a < b {
        vec![(a, b)]
    } else {
        Vec::new()
    };
    LineHit {
        line: t.line,
        column: t.column,
        text: shown,
        ranges,
    }
}

/// What a server's client sends to the window's [`Lsp`].
fn sink(weak: Weak<Shared>, key: Key) -> Sink {
    Arc::new(move |event| {
        let Some(shared) = weak.upgrade() else { return };
        let lsp = Lsp { shared };
        lsp.event(&key, event);
    })
}

impl Lsp {
    fn event(&self, key: &Key, event: Event) {
        match event {
            Event::Diagnostics(d) => {
                if self.diagnostics(key, d) {
                    self.tell(Update::Problems);
                }
            }
            Event::Progress(p) => {
                {
                    let mut st = self.state();
                    let k = (key.clone(), p.token.clone());
                    if p.done {
                        st.progress.remove(&k);
                    } else {
                        let entry = st.progress.entry(k).or_insert_with(|| p.clone());
                        if !p.title.is_empty() {
                            entry.title = p.title.clone();
                        }
                        entry.message = p.message.clone();
                        entry.percentage = p.percentage.or(entry.percentage);
                    }
                }
                self.tell(Update::Status);
            }
            Event::Message { kind, text } => {
                if kind == MessageType::ERROR || kind == MessageType::WARNING {
                    self.tell(Update::Message {
                        error: kind == MessageType::ERROR,
                        text: format!("{}: {text}", key.0),
                    });
                }
            }
            Event::ApplyEdit { edit, label, reply } => {
                let enc = self.encoding_of(key);
                let (edits, outside) = self.file_edits(&edit, enc);
                if outside > 0 {
                    reply.done(
                        false,
                        Some("Monk edits only files inside the folder".into()),
                    );
                    return;
                }
                self.tell(Update::Edit {
                    label,
                    edits,
                    reply,
                });
            }
            Event::Exited { code } => self.crashed(key, code),
        }
    }

    fn encoding_of(&self, key: &Key) -> Encoding {
        match self.state().servers.get(key) {
            Some(Slot::Running(c)) => c.encoding(),
            _ => Encoding::Utf16,
        }
    }

    /// Store a file's problems; whether anything is shown differently.
    fn diagnostics(&self, key: &Key, d: PublishDiagnosticsParams) -> bool {
        let enc = self.encoding_of(key);
        let Some(abs) = monk_lsp::uri::to_path(&d.uri) else {
            return false;
        };
        let Some(rel) = self.rel(&abs) else {
            return false;
        };
        {
            let st = self.state();
            // Problems for an older text than the one open: wait for the
            // next ones.
            if let (Some(doc), Some(v)) = (st.docs.get(&rel), d.version)
                && doc.version != v
            {
                return false;
            }
        }
        let Some(text) = self.text_of(&abs) else {
            return false;
        };
        let index = LineIndex::new(&text, enc);
        let mut list: Vec<Problem> = d
            .diagnostics
            .iter()
            .map(|x| {
                let (from, to) = index.bytes(x.range);
                let (line, column) = line_col(&text, from);
                Problem {
                    from,
                    to,
                    line,
                    column,
                    severity: match x.severity {
                        Some(DiagnosticSeverity::WARNING) => Severity::Warning,
                        Some(DiagnosticSeverity::INFORMATION) => Severity::Info,
                        Some(DiagnosticSeverity::HINT) => Severity::Hint,
                        _ => Severity::Error,
                    },
                    message: x.message.clone(),
                    source: x.source.clone(),
                }
            })
            .collect();
        list.sort_by_key(|p| (p.from, p.severity));
        let mut st = self.state();
        let old = st.problems.get(&rel);
        if old == Some(&list) || (old.is_none() && list.is_empty()) {
            return false;
        }
        if list.is_empty() {
            st.problems.remove(&rel);
        } else {
            st.problems.insert(rel, list);
        }
        true
    }

    /// A server exited on its own: start it again after a pause, a few
    /// times, then leave it stopped.
    fn crashed(&self, key: &Key, code: Option<i32>) {
        let (again, spec) = {
            let mut st = self.state();
            if st.closed {
                return;
            }
            let times = {
                let n = st.crashes.entry(key.clone()).or_insert(0);
                *n += 1;
                *n
            };
            let log = match st.servers.get(key) {
                Some(Slot::Running(c)) => c.log(),
                _ => Vec::new(),
            };
            st.logs.insert(key.clone(), log);
            st.progress.retain(|(k, _), _| k != key);
            let spec = st.specs.get(key).cloned();
            if times > RESTARTS || spec.is_none() {
                let why = match code {
                    Some(c) => format!("exited with code {c}; stopped after {RESTARTS} restarts"),
                    None => format!("stopped after {RESTARTS} restarts"),
                };
                st.servers.insert(key.clone(), Slot::Failed(why));
                (None, None)
            } else {
                st.servers.insert(key.clone(), Slot::Crashed { times });
                (Some(times), spec)
            }
        };
        self.tell(Update::Message {
            error: true,
            text: match again {
                Some(_) => format!("{} stopped; starting it again.", key.0),
                None => format!("{} stopped. Its log is in Settings, Code.", key.0),
            },
        });
        self.tell(Update::Status);
        let (Some(times), Some(spec)) = (again, spec) else {
            return;
        };
        let weak = Arc::downgrade(&self.shared);
        let key = key.clone();
        let _ = thread::Builder::new()
            .name("lsp-restart".into())
            .spawn(move || {
                // 1 s, 2 s, 4 s.
                thread::sleep(Duration::from_secs(1 << (times - 1)));
                let Some(shared) = weak.upgrade() else { return };
                let lsp = Lsp { shared };
                {
                    let mut st = lsp.state();
                    if st.closed || !matches!(st.servers.get(&key), Some(Slot::Crashed { .. })) {
                        return;
                    }
                    st.servers.insert(key.clone(), Slot::Starting);
                }
                lsp.start(key, spec);
            });
    }
}

impl App {
    /// The reviewed form of edits a language server made (a rename, a
    /// code action): one [`FileChange`] per file, checked against the
    /// files on disk, which must hold the text the edits were placed in.
    pub fn plan_edits(&self, edits: &[FileEdits]) -> Result<Vec<FileChange>, AppError> {
        let mut out = Vec::new();
        for f in edits {
            let (text, hash) = self.vault.read_text(&f.path)?;
            if text != f.base {
                return Err(AppError::Invalid(format!(
                    "{} changed since the language server read it; try again",
                    f.path
                )));
            }
            let new = apply(&text, &f.edits);
            if new == text {
                continue;
            }
            out.push(FileChange {
                path: f.path.clone(),
                base_hash: hash,
                hunks: monk_vault::diff::line_diff(&text, &new),
                text: new,
                count: f.edits.len(),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
