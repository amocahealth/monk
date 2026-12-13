//! The core of the Monk desktop app, kept free of any GUI code so that the
//! CLI, tests and the window (`monk-desktop`) share it.
//!
//! [`App`] holds the latest scan of the vault in memory (the file tree,
//! quick switcher, backlinks, search and database views read it), writes
//! through `monk_vault`'s hash-checked paths, and keeps the Relate harness
//! graph in sync as the single writer while the app runs.

pub mod ai;
pub mod answers;
pub mod appearance;
pub mod assets;
pub mod bridges;
pub mod canvas;
mod capture;
pub mod charts;
pub mod chat;
pub mod code;
pub mod commands;
pub mod deeplink;
pub mod discourse;
pub mod embed;
pub mod examples;
pub mod github;
pub mod graph;
pub mod grep;
pub mod handoff;
pub mod layout;
pub mod lsp;
pub mod mcp;
pub mod memory;
pub mod panes;
pub mod pdf;
pub mod project;
pub mod props;
pub mod recent;
pub mod refactor;
pub mod report;
pub mod research;
pub mod settings;
pub mod sglang;
pub mod snippets;
pub mod terminal;
pub mod theme;
pub mod themestore;
mod typed;
pub mod views;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use chrono::Local;
use monk_core::{Config, MONK_DIR, Note};
use monk_graph::Relate;
use monk_vault::base::{self, BaseResult, Clock};
use monk_vault::{Debounce, FileEntry, Resolver, Saved, Target, Vault, VaultWatcher, frontmatter};
use serde::Serialize;
use serde_json::Value;

pub use capture::CaptureOutcome;
pub use monk_vault::periodic::Period;
pub use monk_vault::template::render as render_template;
pub use typed::NewNotePlan;

/// Why an app operation failed.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Reading or scanning the vault failed.
    #[error(transparent)]
    Vault(#[from] monk_vault::VaultError),
    /// A vault edit failed, or was refused.
    #[error(transparent)]
    Edit(#[from] monk_vault::EditError),
    /// The config could not be read or saved.
    #[error(transparent)]
    Config(#[from] monk_core::ConfigError),
    /// A `.base` file could not be read or run.
    #[error(transparent)]
    Base(#[from] base::BaseError),
    /// Watching the vault failed.
    #[error(transparent)]
    Watch(#[from] monk_vault::WatchError),
    /// A harness graph query or write failed.
    #[error(transparent)]
    Graph(#[from] monk_graph::GraphError),
    /// Long-term memory failed: the store, a promotion or a backup.
    #[error(transparent)]
    Memory(#[from] monk_memory::MemoryError),
    /// The request does not make sense; the text says why.
    #[error("{0}")]
    Invalid(String),
}

/// A text file opened for editing.
#[derive(Debug, Clone, Serialize)]
pub struct Doc {
    /// Vault path.
    pub path: String,
    /// The file's text.
    pub text: String,
    /// Hash of the text as read, which a save must match.
    pub hash: String,
}

/// A note as the quick switcher and `[[` autocomplete see it.
#[derive(Debug, Clone, Serialize)]
pub struct NoteMeta {
    /// Vault path.
    pub path: String,
    /// The note's id.
    pub id: String,
    /// The note's title.
    pub title: String,
    /// Its frontmatter aliases.
    pub aliases: Vec<String>,
    /// Its tags.
    pub tags: Vec<String>,
}

/// A note that links to the one shown.
#[derive(Debug, Clone, Serialize)]
pub struct Backlink {
    /// Vault path of the linking note.
    pub path: String,
    /// Its title.
    pub title: String,
    /// The first line in the source that links here, as context.
    pub line: String,
}

/// A search result.
#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    /// Vault path.
    pub path: String,
    /// The note's title.
    pub title: String,
    /// The first matching line, or the start of the body (at most 160 characters).
    pub snippet: String,
}

/// What changed on disk since the last refresh.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Changes {
    /// Vault-relative paths that were written, created, renamed or deleted.
    pub paths: Vec<String>,
}

/// What [`init_vault`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Initialized {
    /// The folder was already a vault; nothing changed.
    pub already: bool,
    /// A `Welcome.md` was written (the folder had no notes at the top).
    pub welcome: bool,
}

/// [`init_vault`], then the research type pack's files (docs/research.md):
/// only new files, so a vault that has its own `Source` type keeps it.
pub fn init_research_vault(path: &Path) -> Result<(), AppError> {
    init_vault(path)?;
    let vault = monk_vault::Vault::open(path)?;
    let pack = monk_vault::packs::pack("research")
        .ok_or_else(|| AppError::Invalid("the research pack is missing".into()))?;
    for op in vault.plan_pack(pack)?.ops() {
        vault.apply_op(&op)?;
    }
    Ok(())
}

/// Make `path` a Monk vault: `.monk/config.toml` with the defaults, and a
/// `.monk/.gitignore` for the local state. A folder without notes gets a
/// `Welcome.md`. Notes already there are left alone.
pub fn init_vault(path: &Path) -> Result<Initialized, AppError> {
    let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", path.display()));
    std::fs::create_dir_all(path).map_err(io)?;
    let monk_dir = path.join(MONK_DIR);
    // `.monk/types/` travels with a vault (in git, say); the config is what
    // makes a folder a Monk vault.
    if monk_dir.join("config.toml").is_file() {
        return Ok(Initialized {
            already: true,
            welcome: false,
        });
    }
    std::fs::create_dir_all(&monk_dir).map_err(io)?;
    Config::default().save(path)?;
    // The graph is derived, history and the trash log are local state, the
    // env file and the graph server's file hold secrets: never commit them.
    let ignore = monk_dir.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(
            ignore,
            "graph/\nviews/\nhistory/\nsite/\nexports/\ncache/\napp.lock\nsync.lock\ntrash.jsonl\n*.env\n*.serve.json*\n*.tmp\nworkspace.json\n",
        )
        .map_err(io)?;
    }
    let has_notes = std::fs::read_dir(path)
        .map_err(io)?
        .flatten()
        .any(|e| e.path().extension().is_some_and(|x| x == "md"));
    if !has_notes {
        std::fs::write(
            path.join("Welcome.md"),
            "# Welcome\n\nThis is your Monk vault. Write Markdown, link notes with \
             [[Wikilinks]], tag them with #tags, then run `monk index`.\n",
        )
        .map_err(io)?;
    }
    Ok(Initialized {
        already: false,
        welcome: !has_notes,
    })
}

/// An open vault: its latest scan, config and harness graph.
pub struct App {
    root: PathBuf,
    vault: Vault,
    config: Config,
    relate: Option<Relate>,
    /// The store kept open while the app runs; `monk` commands started
    /// meanwhile write through it instead of waiting for the lock.
    _server: Option<monk_graph::serve::Server>,
    /// The SGLang server this window started, if any (`sglang`).
    sglang: std::sync::Mutex<Option<sglang::Server>>,
    notes: RwLock<Vec<Note>>,
    /// The vault's other files (attachments, canvases), from the last scan.
    files: RwLock<Vec<String>>,
    /// What the harness graph holds, as this app last wrote it, so a sync
    /// does not read every note back (docs/adr/0034); `None` until the
    /// first sync, and after an error.
    graph_state: std::sync::Mutex<Option<monk_graph::GraphState>>,
}

impl App {
    /// Open the vault at `root` (which must hold `.monk/`) and scan it.
    pub fn open(root: impl Into<PathBuf>) -> Result<App, AppError> {
        let root: PathBuf = root.into();
        if !root.join(MONK_DIR).is_dir() {
            return Err(AppError::Invalid(format!(
                "{} is not a Monk vault (run `monk init` there first)",
                root.display()
            )));
        }
        let config = Config::load(&root)?;
        let vault = Vault::open(&root)?.with_save_interval(config.history.save_interval_secs);
        let relate = Relate::new(&config.graph.relate_bin, config.graph_path(&root));
        // The graph is optional for the app: without `relate` everything but
        // the harness graph still works.
        let relate = relate.version().is_ok().then_some(relate);
        let server = relate
            .as_ref()
            .filter(|_| config.graph.serve)
            .and_then(|_| {
                monk_graph::serve::serve_unless_served(
                    &config.graph.relate_bin,
                    &config.graph_path(&root),
                )
            });
        let scan = vault.scan()?;
        let app = App {
            root,
            vault,
            config,
            relate,
            _server: server,
            sglang: std::sync::Mutex::new(None),
            notes: RwLock::new(scan.notes),
            files: RwLock::new(scan.files),
            graph_state: std::sync::Mutex::new(None),
        };
        app.sync_graph();
        if app.config.agent.is_sglang() && app.config.sglang.autostart {
            let cfg = app.config.clone();
            if let Err(e) = app.sglang_start(&cfg) {
                eprintln!("monk: SGLang did not start: {e}");
            }
        }
        Ok(app)
    }

    /// Open the folder at `root` as a project (docs/adr/0026): no graph,
    /// no agent, its state in the user's data folder, its file list
    /// following `.gitignore`. Nothing is written into `root`.
    pub fn open_project(root: impl Into<PathBuf>) -> Result<App, AppError> {
        App::open_project_in(root, &project::data_dir())
    }

    /// [`App::open_project`] with its state under the data folder `data`.
    pub fn open_project_in(root: impl Into<PathBuf>, data: &Path) -> Result<App, AppError> {
        let root: PathBuf = root.into();
        let state = project::state_dir_in(data, &root);
        let vault = Vault::open_project(&root, &state)?;
        project::prepare(&state, &root)?;
        let scan = vault.scan()?;
        Ok(App {
            root,
            vault,
            config: Config::default(),
            relate: None,
            _server: None,
            sglang: std::sync::Mutex::new(None),
            notes: RwLock::new(scan.notes),
            files: RwLock::new(scan.files),
            graph_state: std::sync::Mutex::new(None),
        })
    }

    /// Open `root` as a vault if it has `.monk/`, else as a project.
    pub fn open_folder(root: impl Into<PathBuf>) -> Result<App, AppError> {
        let root: PathBuf = root.into();
        if project::is_vault(&root) {
            App::open(root)
        } else {
            App::open_project(root)
        }
    }

    /// Whether this folder was opened as a project rather than a vault.
    pub fn is_project(&self) -> bool {
        self.vault.is_project()
    }

    /// Where Monk keeps its own files for this folder: `.monk/` in a vault,
    /// the project's folder in the data folder for a project.
    pub fn state_dir(&self) -> &Path {
        self.vault.state_dir()
    }

    /// The vault's folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The vault's config, as loaded when it was opened.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Whether the harness graph is there (`relate` was found).
    pub fn has_graph(&self) -> bool {
        self.relate.is_some()
    }

    fn notes(&self) -> std::sync::RwLockReadGuard<'_, Vec<Note>> {
        self.notes.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Re-scan the vault and sync the graph. Returns the notes whose
    /// content changed, appeared or disappeared.
    pub fn refresh(&self) -> Result<Vec<String>, AppError> {
        let scan = self.vault.scan()?;
        let fresh = scan.notes;
        *self.files.write().unwrap_or_else(|e| e.into_inner()) = scan.files;
        let changed = {
            let old = self.notes();
            let before: BTreeSet<(&str, &str)> = old
                .iter()
                .map(|n| (n.path.as_str(), n.hash.as_str()))
                .collect();
            let after: BTreeSet<(&str, &str)> = fresh
                .iter()
                .map(|n| (n.path.as_str(), n.hash.as_str()))
                .collect();
            before
                .symmetric_difference(&after)
                .map(|(p, _)| (*p).to_owned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        };
        *self.notes.write().unwrap_or_else(|e| e.into_inner()) = fresh;
        self.sync_graph();
        Ok(changed)
    }

    /// Bring the scan up to date with the paths of one watcher batch,
    /// reading only those files, and sync the graph. A batch that cannot be
    /// applied file by file (lost events, a folder, a project) re-scans.
    /// Returns the notes whose content changed, appeared or disappeared.
    pub fn refresh_batch(&self, batch: &monk_vault::Batch) -> Result<Vec<String>, AppError> {
        let folder = |p: &Path| p.extension().is_none() || self.root.join(p).is_dir();
        if batch.rescan || self.is_project() || batch.paths.iter().any(|p| folder(p)) {
            return self.refresh();
        }
        let rels: Vec<String> = batch.paths.iter().map(|p| slash_path(p)).collect();
        let reloaded = {
            let mut notes = self.notes.write().unwrap_or_else(|e| e.into_inner());
            let before: std::collections::HashMap<String, String> = rels
                .iter()
                .filter_map(|r| notes.iter().find(|n| &n.path == r))
                .map(|n| (n.path.clone(), n.hash.clone()))
                .collect();
            let mut files = self.files.write().unwrap_or_else(|e| e.into_inner());
            let r = self.vault.reload_paths(&mut notes, &mut files, &rels);
            for issue in &r.issues {
                eprintln!("monk: skipped {}: {}", issue.path.display(), issue.error);
            }
            let mut changed: Vec<String> = r
                .read
                .iter()
                .filter(|p| {
                    let now = notes.iter().find(|n| &n.path == *p).map(|n| &n.hash);
                    before.get(*p) != now
                })
                .cloned()
                .collect();
            changed.extend(r.removed);
            changed
        };
        self.sync_graph();
        Ok(reloaded)
    }

    fn sync_graph(&self) {
        let Some(relate) = &self.relate else { return };
        // One sync at a time across processes (the CLI, `monk watch`).
        let _lock = monk_graph::sync_lock(&self.root);
        let notes = self.notes().clone();
        let files = self.files.read().unwrap_or_else(|e| e.into_inner()).clone();
        let (canvases, _) = monk_vault::canvas::load_all(&self.vault, &files, &notes);
        let mut state = self.graph_state.lock().unwrap_or_else(|e| e.into_inner());
        for attempt in 1..=3u64 {
            let synced = (|| {
                let s = match state.as_mut() {
                    Some(s) => s,
                    None => state.insert(monk_graph::GraphState::read(relate)?),
                };
                monk_graph::sync_state(relate, &notes, &canvases, false, s)
            })();
            match synced {
                Ok(_) => return,
                Err(e) => {
                    // What the graph holds is no longer known for sure.
                    *state = None;
                    if e.is_retryable() && attempt < 3 {
                        thread::sleep(Duration::from_millis(250 * attempt));
                    } else {
                        eprintln!("monk: graph sync failed (the app keeps working): {e}");
                        return;
                    }
                }
            }
        }
    }

    /// Watch the vault; call `on_change` after each burst of changes has
    /// been scanned. Runs until the process exits.
    pub fn watch(
        self: &Arc<Self>,
        on_change: impl Fn(Changes) + Send + 'static,
    ) -> Result<(), AppError> {
        let watcher = if self.is_project() {
            VaultWatcher::project(&self.root)?
        } else {
            VaultWatcher::new(&self.root)?
        };
        let app = Arc::clone(self);
        thread::Builder::new()
            .name("monk-watch".into())
            .spawn(move || {
                let debounce = Debounce {
                    quiet: Duration::from_millis(200),
                    ..Debounce::default()
                };
                loop {
                    let batch = match watcher.next_batch(debounce, None) {
                        Ok(Some(b)) => b,
                        Ok(None) => return,
                        Err(e) => {
                            eprintln!("monk: watcher stopped: {e}");
                            return;
                        }
                    };
                    let mut paths: BTreeSet<String> =
                        batch.paths.iter().map(|p| slash_path(p)).collect();
                    match app.refresh_batch(&batch) {
                        Ok(changed) => paths.extend(changed),
                        Err(e) => eprintln!("monk: re-scan failed: {e}"),
                    }
                    on_change(Changes {
                        paths: paths.into_iter().collect(),
                    });
                }
            })
            .map_err(|e| AppError::Invalid(format!("cannot start the watcher: {e}")))?;
        Ok(())
    }

    // ------------------------------------------------------------ reading

    /// Every folder and file in the vault, sorted by path, for the file tree. Hidden files are left out.
    pub fn files(&self) -> Result<Vec<FileEntry>, AppError> {
        Ok(self.vault.files()?)
    }

    /// Every note as the quick switcher and `[[` autocomplete see it, from the last scan.
    pub fn note_index(&self) -> Vec<NoteMeta> {
        self.notes()
            .iter()
            .map(|n| NoteMeta {
                path: n.path.clone(),
                id: n.id.as_str().to_owned(),
                title: n.title.clone(),
                aliases: n.aliases.clone(),
                tags: n.tags.clone(),
            })
            .collect()
    }

    /// Every tag with how many notes use it, most used first.
    pub fn tags(&self) -> Vec<(String, usize)> {
        let mut counts = std::collections::BTreeMap::<String, usize>::new();
        for n in self.notes().iter() {
            for t in &n.tags {
                *counts.entry(t.clone()).or_default() += 1;
            }
        }
        let mut v: Vec<_> = counts.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// Every frontmatter key in use, with the values seen (for property
    /// pickers and kanban columns), sorted.
    pub fn properties(&self) -> Vec<(String, Vec<Value>)> {
        let mut map = std::collections::BTreeMap::<String, Vec<Value>>::new();
        for n in self.notes().iter() {
            if let Value::Object(m) = &n.frontmatter {
                for (k, v) in m {
                    let seen = map.entry(k.clone()).or_default();
                    if !v.is_null() && !seen.contains(v) && seen.len() < 50 {
                        seen.push(v.clone());
                    }
                }
            }
        }
        map.into_iter().collect()
    }

    /// Read a text file for editing.
    pub fn read(&self, path: &str) -> Result<Doc, AppError> {
        let (text, hash) = self.vault.read_text(path)?;
        Ok(Doc {
            path: path.to_owned(),
            text,
            hash,
        })
    }

    /// Read a file's bytes.
    pub fn read_bytes(&self, path: &str) -> Result<Vec<u8>, AppError> {
        Ok(self.vault.read_bytes(path)?)
    }

    /// The absolute path of a vault file, for the asset server
    /// ([`assets::Assets::share`]). Refuses paths outside the vault and
    /// under `.monk/` or `.git/`.
    pub fn asset_path(&self, path: &str) -> Result<std::path::PathBuf, AppError> {
        Ok(self.vault.file_path(path)?)
    }

    /// The note a `[[link]]` target points to, as a path.
    pub fn resolve(&self, target: &str) -> Option<String> {
        let notes = self.notes();
        let resolver = Resolver::new(&notes);
        match resolver.resolve(target) {
            Target::Note(id) => notes.iter().find(|n| n.id == id).map(|n| n.path.clone()),
            Target::Missing(_) => None,
        }
    }

    /// The notes that link to the note at `path`, each with the first line that does.
    pub fn backlinks(&self, path: &str) -> Vec<Backlink> {
        let notes = self.notes();
        let Some(target) = notes.iter().find(|n| n.path == path) else {
            return Vec::new();
        };
        let resolver = Resolver::new(&notes);
        let mut out = Vec::new();
        for n in notes.iter().filter(|n| n.path != path) {
            let link = n.links.iter().find(
                |l| matches!(resolver.resolve(&l.target), Target::Note(ref id) if *id == target.id),
            );
            if let Some(link) = link {
                let line = n
                    .body
                    .lines()
                    .find(|l| l.contains(&link.target))
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .take(200)
                    .collect();
                out.push(Backlink {
                    path: n.path.clone(),
                    title: n.title.clone(),
                    line,
                });
            }
        }
        out.sort_by_key(|a| a.title.to_lowercase());
        out
    }

    /// Search with Obsidian's syntax ([`monk_vault::search`]) over the
    /// notes' bodies: words, `"phrases"`, `OR`, `-`, `tag:`, `path:`,
    /// `[property:value]` and the rest. Notes whose title holds the words
    /// rank first. A query that does not parse (a bad `/regex/`) finds
    /// nothing.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let Ok(expr) = monk_vault::search::parse(query) else {
            return Vec::new();
        };
        let notes = self.notes();
        monk_vault::search::search(&expr, &notes, |n| Some(n.body.clone()))
            .into_iter()
            .take(limit)
            .map(|h| {
                let snippet = match h.lines.first() {
                    Some((_, line)) => line.chars().take(160).collect(),
                    None => notes
                        .iter()
                        .find(|n| n.path == h.path)
                        .map(|n| {
                            n.body
                                .chars()
                                .take(160)
                                .collect::<String>()
                                .replace('\n', " ")
                        })
                        .unwrap_or_default(),
                };
                Hit {
                    path: h.path,
                    title: h.title,
                    snippet,
                }
            })
            .collect()
    }

    /// Run a view of a `.base` file. `view` is a view name or index; the
    /// first view when `None`. `this` in its expressions is the file.
    pub fn base(&self, path: &str, view: Option<&str>) -> Result<BaseResult, AppError> {
        let (text, _) = self.vault.read_text(path)?;
        let this = monk_vault::parse_note(std::path::Path::new(path), "");
        self.run_base(&text, view, &this)
    }

    /// Run a view of the `block`th ` ```base ` block (from 0) in the note at
    /// `path`. `this` in its expressions is that note, as in Obsidian.
    pub fn base_block(
        &self,
        path: &str,
        block: usize,
        view: Option<&str>,
    ) -> Result<BaseResult, AppError> {
        let (text, _) = self.vault.read_text(path)?;
        let mut note = monk_vault::parse_note(std::path::Path::new(path), &text);
        if let Some(scanned) = self.notes().iter().find(|n| n.path == note.path) {
            note.mtime = scanned.mtime;
        }
        let yaml = note.base_blocks.get(block).cloned().ok_or_else(|| {
            AppError::Invalid(format!(
                "{path} has {} base block(s); there is no block {}",
                note.base_blocks.len(),
                block + 1
            ))
        })?;
        self.run_base(&yaml, view, &note)
    }

    /// A ` ```base ` block's YAML run with note `path` as `this`, as the
    /// editor shows it: `path`'s saved version, so `this` matches the file.
    pub fn base_in(
        &self,
        path: &str,
        yaml: &str,
        view: Option<&str>,
    ) -> Result<BaseResult, AppError> {
        let this = self
            .notes()
            .iter()
            .find(|n| n.path == path)
            .cloned()
            .unwrap_or_else(|| monk_vault::parse_note(std::path::Path::new(path), ""));
        self.run_base(yaml, view, &this)
    }

    /// Like [`App::base`] for `.base` text that is not saved yet.
    pub fn base_text(&self, text: &str, view: Option<&str>) -> Result<BaseResult, AppError> {
        let this = monk_vault::parse_note(std::path::Path::new(""), "");
        self.run_base(text, view, &this)
    }

    fn run_base(
        &self,
        text: &str,
        view: Option<&str>,
        this: &Note,
    ) -> Result<BaseResult, AppError> {
        let b = base::parse_base(text)?;
        let index = match view {
            None => 0,
            Some(v) => b
                .view_index(v)
                .or_else(|| v.parse().ok())
                .ok_or_else(|| AppError::Invalid(format!("no view named {v:?}")))?,
        };
        Ok(b.run(index, &self.notes(), &clock(), Some(this))?)
    }

    // ------------------------------------------------------------ writing

    /// Save text the user typed. See [`Vault::write_text`].
    pub fn save(&self, path: &str, base_hash: Option<&str>, text: &str) -> Result<Saved, AppError> {
        let saved = self.vault.write_text(path, base_hash, text)?;
        if matches!(saved, Saved::Written { .. }) {
            self.note_written(path, text);
        }
        Ok(saved)
    }

    /// Set one frontmatter property, as a view cell edit does. The note is
    /// read fresh and written only if it did not change in between, so the
    /// edit merges with whatever else is in the file.
    pub fn set_property(&self, path: &str, key: &str, value: &Value) -> Result<Saved, AppError> {
        let key = key.strip_prefix("note.").unwrap_or(key);
        if key.is_empty() || key.starts_with("file.") || key.starts_with("formula.") {
            return Err(AppError::Invalid(format!("{key} cannot be edited")));
        }
        for _ in 0..3 {
            let (text, hash) = self.vault.read_text(path)?;
            let new = frontmatter::set_property(&text, key, value);
            match self.save(path, Some(&hash), &new)? {
                Saved::Conflict { .. } => continue,
                written => return Ok(written),
            }
        }
        Ok(Saved::Conflict { current: None })
    }

    /// Create a note in `folder` with `properties` in its frontmatter, from
    /// a template when one is given.
    pub fn create_note(
        &self,
        folder: &str,
        title: &str,
        template: Option<&str>,
        properties: &serde_json::Map<String, Value>,
    ) -> Result<Doc, AppError> {
        let title = if title.trim().is_empty() {
            "Untitled"
        } else {
            title.trim()
        };
        let mut text = match template {
            Some(t) => {
                monk_vault::template::render(&self.vault.read_text(t)?.0, title, &Local::now())
            }
            None => String::new(),
        };
        for (k, v) in properties {
            text = frontmatter::set_property(&text, k, v);
        }
        let path = self.vault.create_note(folder, title, &text)?;
        self.note_written(&path, &text);
        self.read(&path)
    }

    /// Create a `.base` or `.canvas` file.
    pub fn create_file(
        &self,
        folder: &str,
        title: &str,
        ext: &str,
        text: &str,
    ) -> Result<Doc, AppError> {
        let path = self.vault.create_file(folder, title, ext, text)?;
        self.read(&path)
    }

    /// Templates: the notes in the configured templates folder.
    pub fn templates(&self) -> Vec<String> {
        let folder = format!("{}/", slash_path(&self.config.app.templates));
        self.notes()
            .iter()
            .filter(|n| n.path.starts_with(&folder))
            .map(|n| n.path.clone())
            .collect()
    }

    /// Open today's (or `date`'s) daily note, creating it if needed. See
    /// [`App::periodic`].
    pub fn daily(&self, date: Option<&str>) -> Result<Doc, AppError> {
        self.periodic(Period::Day, date)
    }

    /// Open the daily, weekly or monthly note holding today (or `date`),
    /// creating it from its template if needed. Folders, name formats and
    /// templates come from Obsidian's settings when it has them
    /// ([`monk_vault::periodic`]). In the template, `{{date}}` is the day
    /// the period starts and `{{title}}` the note's name.
    pub fn periodic(&self, period: Period, date: Option<&str>) -> Result<Doc, AppError> {
        let now = Local::now();
        let day = match date {
            Some(d) => monk_vault::expr::parse_date(d)
                .map(monk_vault::expr::date_string)
                .and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok())
                .ok_or_else(|| AppError::Invalid(format!("not a date: {d}")))?,
            None => now.date_naive(),
        };
        let settings = self.vault.schema().periodic;
        let (path, start) = settings.note_for(period, day);
        if let Ok(doc) = self.read(&path) {
            return Ok(doc);
        }
        let when = start
            .and_time(now.time())
            .and_local_timezone(Local)
            .single()
            .unwrap_or(now);
        let title = path
            .rsplit('/')
            .next()
            .and_then(|n| n.strip_suffix(".md"))
            .unwrap_or(&path)
            .to_owned();
        let template = settings
            .get(period)
            .template
            .as_deref()
            .and_then(|t| self.vault.read_text(t).ok());
        let text = match template {
            Some((t, _)) => monk_vault::template::render(&t, &title, &when),
            None => format!("# {title}\n\n"),
        };
        match self.save(&path, None, &text)? {
            // Created, or someone else created it a moment ago: open it.
            Saved::Written { .. } | Saved::Conflict { .. } => self.read(&path),
        }
    }

    /// Quick capture: see [`monk_core::AppConfig::capture`].
    pub fn capture(&self, text: &str) -> Result<CaptureOutcome, AppError> {
        capture::capture(self, text)
    }

    /// Keep the in-memory scan current right after our own write, before
    /// the watcher reports it.
    fn note_written(&self, path: &str, text: &str) {
        if !path.to_ascii_lowercase().ends_with(".md") {
            return;
        }
        let mut note = monk_vault::parse_note(Path::new(path), text);
        note.mtime = Some(Local::now().timestamp_millis());
        self.vault.schema().apply(&mut note);
        monk_vault::attach(&mut note, &self.vault.file_index());
        let mut notes = self.notes.write().unwrap_or_else(|e| e.into_inner());
        match notes.iter_mut().find(|n| n.path == path) {
            Some(slot) => *slot = note,
            None => {
                notes.push(note);
                notes.sort_by(|a, b| a.id.cmp(&b.id));
            }
        }
    }
}

pub(crate) fn clock() -> Clock {
    let now = Local::now();
    Clock {
        today: now.format("%Y-%m-%d").to_string(),
        // Local wall-clock time, so `now()` and dates in notes compare as the
        // user reads them.
        now_ms: now.naive_local().and_utc().timestamp_millis(),
    }
}

fn slash_path(p: &Path) -> String {
    p.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
