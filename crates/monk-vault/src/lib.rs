//! Reading a Markdown vault.
//!
//! The vault is the source of truth. This crate reads it; the one way it
//! writes is through `edit`: [`Vault::apply_patch`] and [`Vault::apply_op`],
//! for a [`Patch`] or [`FileOp`] the user has reviewed (docs/adr/0005).

pub mod attachments;
pub mod base;
pub mod canvas;
pub mod chart;
pub mod citations;
pub mod cite;
pub mod compose;
pub mod conflicts;
pub mod content;
pub mod diff;
pub mod digest;
mod edit;
pub mod expr;
mod files;
mod fix;
pub mod frontmatter;
pub mod history;
pub mod import;
pub mod mentions;
pub mod packs;
mod parse;
pub mod periodic;
pub mod project;
pub mod props;
mod refactor;
mod resolve;
pub mod search;
pub mod tasks;
pub mod template;
pub mod types;
pub mod watch;

use std::fs;
use std::path::{Path, PathBuf};

use monk_core::{MONK_DIR, Note};
use walkdir::{DirEntry, WalkDir};

pub use conflicts::{ConflictCopy, Keep, Resolution};
pub use edit::{Applied, EDITABLE, EditError, FileOp, Patch, Saved, TRASH_DIR, file_stem_for};
pub use files::{MovePlan, TrashEntry};
pub use fix::{FixPlan, FixSkip};
pub use parse::{base_blocks, fenced_blocks, parse_note, percent_decode, percent_encode_path};
pub use project::MAX_PROJECT_FILES;
pub use resolve::{
    FileIndex, ResolvedLink, Resolver, Target, citekey, is_attachment, link_key, name_keys,
};
pub use types::{CheckIssue, OBSIDIAN_TYPES, PropDef, Relation, Schema, TypeDef};
pub use watch::{Batch, Debounce, VaultWatcher, WatchError};

/// Directories never scanned: Monk's own state, other apps' state, VCS.
const SKIP_DIRS: &[&str] = &[MONK_DIR, ".obsidian", ".git", ".trash", "node_modules"];

/// Why a vault could not be opened or walked.
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// The root is missing or not a folder.
    #[error("vault root {0} is not a directory")]
    NotADirectory(PathBuf),
    /// Walking the vault's folders failed.
    #[error("cannot walk vault: {0}")]
    Walk(#[from] walkdir::Error),
}

/// A file that could not be read; the scan continues without it.
#[derive(Debug)]
pub struct ScanIssue {
    /// Full path of the file.
    pub path: PathBuf,
    /// Why it could not be read.
    pub error: std::io::Error,
}

/// What [`Vault::scan`] found.
#[derive(Debug, Default)]
pub struct Scan {
    /// Every readable note, sorted by id.
    pub notes: Vec<Note>,
    /// Notes that could not be read.
    pub issues: Vec<ScanIssue>,
    /// Every other file (attachments, `.base`, `.canvas`, …), vault paths
    /// sorted, hidden files left out.
    pub files: Vec<String>,
}

/// What [`Vault::reload_paths`] did.
#[derive(Debug, Default)]
pub struct Reloaded {
    /// Vault paths of the notes read again (new ones included).
    pub read: Vec<String>,
    /// Vault paths of the notes dropped: their file is gone.
    pub removed: Vec<String>,
    /// Notes that could not be read; they were dropped.
    pub issues: Vec<ScanIssue>,
    /// A file that is not a note came or went, or a canvas changed.
    pub files_changed: bool,
}

/// A vault on disk: a folder of Markdown notes and their files.
pub struct Vault {
    root: PathBuf,
    /// Monk's own files for this folder: `<root>/.monk` for a vault, a
    /// folder in the user's data folder for a project (docs/adr/0026).
    state: PathBuf,
    /// Where deletes go: `<root>/.trash` for a vault, `<state>/trash` for a
    /// project, so nothing appears in its repository.
    trash: PathBuf,
    /// A folder opened as a project: its listing follows `.gitignore`.
    project: bool,
    history: history::History,
    /// Saves ([`Vault::write_text`]) keep at most one history version per
    /// note per this many milliseconds.
    save_interval_ms: i64,
    /// The hash each path got from this process's last save: only such a
    /// version may be replaced without a snapshot.
    own_saves: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

/// Default of `[history] save_interval_secs`: Obsidian's file recovery
/// interval.
pub const SAVE_INTERVAL_SECS: u64 = 300;

/// What a file in the vault is, for the app's file tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    /// A folder.
    Folder,
    /// A Markdown note (`.md`).
    Note,
    /// A database view (`.base`).
    Base,
    /// A board (`.canvas`).
    Canvas,
    /// A PDF.
    Pdf,
    /// An image: PNG, JPEG, GIF, WebP, SVG, AVIF or BMP.
    Image,
    /// Source code or other plain text, edited in the code editor
    /// ([`TEXT_EXTS`], [`TEXT_NAMES`]).
    Code,
    /// Any other file.
    Other,
}

/// A folder or file in the vault's file tree.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FileEntry {
    /// Vault-relative, `/`-separated.
    pub path: String,
    /// What it is.
    pub kind: FileKind,
}

impl FileKind {
    /// The kind of a file, from its extension (any case). Never `Folder`.
    pub fn of(path: &Path) -> FileKind {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("md") => FileKind::Note,
            Some("base") => FileKind::Base,
            Some("canvas") => FileKind::Canvas,
            Some("pdf") => FileKind::Pdf,
            Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "avif" | "bmp") => {
                FileKind::Image
            }
            _ if is_text_name(path) => FileKind::Code,
            _ => FileKind::Other,
        }
    }
}

/// Extensions (lowercase) of the text files the code editor opens, besides
/// notes, `.base` views and `.canvas` boards.
pub const TEXT_EXTS: &[&str] = &[
    "rs",
    "py",
    "pyi",
    "pyw",
    "js",
    "mjs",
    "cjs",
    "jsx",
    "ts",
    "mts",
    "cts",
    "tsx",
    "json",
    "jsonc",
    "json5",
    "toml",
    "yaml",
    "yml",
    "go",
    "mod",
    "sum",
    "c",
    "h",
    "cpp",
    "cc",
    "cxx",
    "hpp",
    "hh",
    "hxx",
    "ipp",
    "cs",
    "java",
    "kt",
    "kts",
    "swift",
    "scala",
    "rb",
    "php",
    "lua",
    "pl",
    "r",
    "jl",
    "dart",
    "ex",
    "exs",
    "erl",
    "hs",
    "ml",
    "mli",
    "zig",
    "nim",
    "v",
    "sh",
    "bash",
    "zsh",
    "fish",
    "ps1",
    "bat",
    "cmd",
    "html",
    "htm",
    "xhtml",
    "xml",
    "svelte",
    "vue",
    "css",
    "scss",
    "sass",
    "less",
    "sql",
    "graphql",
    "gql",
    "proto",
    "txt",
    "log",
    "csv",
    "tsv",
    "ini",
    "cfg",
    "conf",
    "properties",
    "env",
    "lock",
    "gradle",
    "cmake",
    "mk",
    "dockerfile",
    "tf",
    "hcl",
    "nix",
    "rst",
    "adoc",
    "tex",
    "bib",
    "diff",
    "patch",
    "code-workspace",
];

/// Whole names of text files whose extension says nothing.
pub const TEXT_NAMES: &[&str] = &[
    "Makefile",
    "makefile",
    "GNUmakefile",
    "Dockerfile",
    "Containerfile",
    "Justfile",
    "justfile",
    "Rakefile",
    "Gemfile",
    "Procfile",
    "Vagrantfile",
    "PKGBUILD",
    "LICENSE",
    "LICENCE",
    "COPYING",
    "README",
    "CHANGELOG",
    "AUTHORS",
    "NOTICE",
    "CODEOWNERS",
    ".gitignore",
    ".gitattributes",
    ".gitmodules",
    ".editorconfig",
    ".dockerignore",
    ".npmrc",
    ".nvmrc",
    ".prettierrc",
    ".babelrc",
    ".bashrc",
    ".bash_profile",
    ".zshrc",
    ".profile",
];

/// The largest text file the code editor opens.
pub const MAX_TEXT_BYTES: u64 = 5 * 1024 * 1024;

/// Whether the file at `path` is one the code editor opens, by its name.
pub fn is_text_name(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if TEXT_NAMES.contains(&name) {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| TEXT_EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

impl Vault {
    /// Open the vault at `root`. Reads nothing yet; fails if `root` is not a
    /// folder.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, VaultError> {
        let root = root.into();
        if !root.is_dir() {
            return Err(VaultError::NotADirectory(root));
        }
        Ok(Vault {
            history: history::History::new(&root),
            state: root.join(MONK_DIR),
            trash: root.join(TRASH_DIR),
            project: false,
            root,
            save_interval_ms: SAVE_INTERVAL_SECS as i64 * 1000,
            own_saves: Default::default(),
        })
    }

    /// Open the folder at `root` as a project (docs/adr/0026): Monk's state
    /// (history, trash and its log) lives in `state`, outside the folder,
    /// and the file list follows `.gitignore`. Nothing is written into
    /// `root` but the user's own edits.
    pub fn open_project(
        root: impl Into<PathBuf>,
        state: impl Into<PathBuf>,
    ) -> Result<Self, VaultError> {
        let root = root.into();
        if !root.is_dir() {
            return Err(VaultError::NotADirectory(root));
        }
        let state = state.into();
        Ok(Vault {
            history: history::History::at(state.join("history")),
            trash: state.join("trash"),
            state,
            project: true,
            root,
            save_interval_ms: SAVE_INTERVAL_SECS as i64 * 1000,
            own_saves: Default::default(),
        })
    }

    /// Whether this folder was opened as a project ([`Vault::open_project`]).
    pub fn is_project(&self) -> bool {
        self.project
    }

    /// Where Monk keeps its own files for this folder: `.monk/` in a vault,
    /// the project's folder in the data folder for a project.
    pub fn state_dir(&self) -> &Path {
        &self.state
    }

    /// Where deleted files go.
    pub fn trash_dir(&self) -> &Path {
        &self.trash
    }

    /// Keep one history version per note per `secs` of saves
    /// (`[history] save_interval_secs`); 0 keeps every save.
    pub fn with_save_interval(mut self, secs: u64) -> Self {
        self.save_interval_ms = i64::try_from(secs.saturating_mul(1000)).unwrap_or(i64::MAX);
        self
    }

    /// The vault's root folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Earlier versions of the vault's notes (docs/adr/0008).
    pub fn history(&self) -> &history::History {
        &self.history
    }

    /// Every folder and file the scan would visit (not only notes), sorted
    /// by path, for a file tree. Hidden files are left out.
    pub fn files(&self) -> Result<Vec<FileEntry>, VaultError> {
        if self.project {
            return Ok(self.project_files());
        }
        let mut out = Vec::new();
        let walker = WalkDir::new(&self.root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !(skipped(e) || hidden(e)));
        for entry in walker {
            let entry = entry?;
            if entry.depth() == 0 {
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(&self.root)
                .expect("walkdir yields paths under the root");
            let path = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let kind = if entry.file_type().is_dir() {
                FileKind::Folder
            } else if entry.file_type().is_file() {
                FileKind::of(rel)
            } else {
                continue;
            };
            out.push(FileEntry { path, kind });
        }
        out.sort_by_key(|a| a.path.to_lowercase());
        Ok(out)
    }

    /// Parse every `.md` file, sorted by id, with properties typed by the
    /// vault's [`Schema`]. Unreadable files (bad UTF-8, permissions) are
    /// reported in [`Scan::issues`] instead of failing.
    pub fn scan(&self) -> Result<Scan, VaultError> {
        if self.project {
            return Ok(self.project_scan());
        }
        let mut scan = Scan::default();
        let walker = WalkDir::new(&self.root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !skipped(e));
        for entry in walker {
            let entry = entry?;
            if !entry.file_type().is_file() {
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(&self.root)
                .expect("walkdir yields paths under the root");
            if !is_markdown(entry.path()) {
                if !rel
                    .components()
                    .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
                {
                    scan.files.push(slash(rel));
                }
                continue;
            }
            match fs::read_to_string(entry.path()) {
                Ok(text) => {
                    let mut note = parse_note(rel, &text);
                    note.mtime = mtime_ms(entry.path());
                    scan.notes.push(note);
                }
                Err(error) => scan.issues.push(ScanIssue {
                    path: entry.path().to_path_buf(),
                    error,
                }),
            }
        }
        scan.notes.sort_by(|a, b| a.id.cmp(&b.id));
        scan.files.sort();
        let schema = self.schema();
        let files = FileIndex::new(scan.files.iter().cloned());
        for note in &mut scan.notes {
            schema.apply(note);
            attach(note, &files);
        }
        Ok(scan)
    }

    /// Bring a scan up to date with these vault paths (notes or other
    /// files) without walking the vault: each named note is read and
    /// parsed again, or dropped when it is gone; other files are added to or
    /// removed from `files`. Notes stay sorted by id, as [`Vault::scan`]
    /// leaves them, and are typed and attached as a scan would. A folder
    /// path, or a project, cannot be applied this way: call
    /// [`Vault::scan`].
    pub fn reload_paths(
        &self,
        notes: &mut Vec<Note>,
        files: &mut Vec<String>,
        rels: &[String],
    ) -> Reloaded {
        let mut out = Reloaded::default();
        let mut changed: Vec<monk_core::NoteId> = Vec::new();
        for rel in rels {
            let abs = self.root.join(rel);
            if is_markdown(Path::new(rel)) {
                let id = monk_core::NoteId::from_rel_path(Path::new(rel));
                let at = notes.binary_search_by(|n| n.id.as_str().cmp(id.as_str()));
                match fs::read_to_string(&abs) {
                    Ok(text) => {
                        let mut note = parse_note(Path::new(rel), &text);
                        note.mtime = mtime_ms(&abs);
                        match at {
                            Ok(i) => notes[i] = note,
                            Err(i) => notes.insert(i, note),
                        }
                        changed.push(id);
                    }
                    Err(error) => {
                        if let Ok(i) = at {
                            notes.remove(i);
                            out.removed.push(rel.clone());
                        }
                        if abs.exists() {
                            out.issues.push(ScanIssue { path: abs, error });
                        }
                    }
                }
            } else if !rel.split('/').any(|c| c.starts_with('.')) {
                match (abs.is_file(), files.binary_search(rel)) {
                    (true, Err(i)) => {
                        files.insert(i, rel.clone());
                        out.files_changed = true;
                    }
                    (false, Ok(i)) => {
                        files.remove(i);
                        out.files_changed = true;
                    }
                    _ => {}
                }
                out.files_changed |= rel.to_ascii_lowercase().ends_with(".canvas");
            }
        }
        let schema = self.schema();
        let index = FileIndex::new(files.iter().cloned());
        for n in notes.iter_mut() {
            let read = changed.contains(&n.id);
            // A file that came or went can change where any note's
            // attachment links go; otherwise only the notes read again.
            if read {
                schema.apply(n);
            }
            if read || out.files_changed {
                attach(n, &index);
            }
        }
        out.read = changed
            .iter()
            .filter_map(|id| {
                notes
                    .binary_search_by(|n| n.id.as_str().cmp(id.as_str()))
                    .ok()
                    .map(|i| notes[i].path.clone())
            })
            .collect();
        out
    }

    /// The vault's attachments and other non-note files, for
    /// [`attach`]ing a note read on its own.
    pub fn file_index(&self) -> FileIndex {
        let files = self
            .files()
            .unwrap_or_default()
            .into_iter()
            .filter(|f| !matches!(f.kind, FileKind::Folder | FileKind::Note))
            .map(|f| f.path);
        FileIndex::new(files)
    }
}

/// Point each of `note`'s links to an attachment at the file it reaches
/// ([`monk_core::Link::file`]), if any.
pub fn attach(note: &mut Note, files: &FileIndex) {
    for l in &mut note.links {
        if resolve::is_attachment(&l.target) {
            l.file = files.resolve_from(&l.target, &note.path).map(str::to_owned);
        }
    }
}

fn slash(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Modification time in milliseconds since the Unix epoch.
pub(crate) fn mtime_ms(path: &Path) -> Option<i64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let ms = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    i64::try_from(ms).ok()
}

fn hidden(entry: &DirEntry) -> bool {
    entry
        .file_name()
        .to_str()
        .is_some_and(|n| n.starts_with('.'))
}

fn skipped(entry: &DirEntry) -> bool {
    entry.file_type().is_dir()
        && entry
            .file_name()
            .to_str()
            .is_some_and(|name| SKIP_DIRS.contains(&name))
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
}
