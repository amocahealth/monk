//! Reading a Markdown vault.
//!
//! The vault is the source of truth. This crate only reads it; writing notes
//! is the agent's job and goes through explicit, user-approved edits.

mod parse;
mod resolve;
pub mod watch;

use std::fs;
use std::path::{Path, PathBuf};

use monk_core::{MONK_DIR, Note};
use walkdir::{DirEntry, WalkDir};

pub use parse::parse_note;
pub use resolve::{ResolvedLink, Resolver, Target};
pub use watch::{Batch, Debounce, VaultWatcher, WatchError};

/// Directories never scanned: Monk's own state, other apps' state, VCS.
const SKIP_DIRS: &[&str] = &[MONK_DIR, ".obsidian", ".git", ".trash", "node_modules"];

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("vault root {0} is not a directory")]
    NotADirectory(PathBuf),
    #[error("cannot walk vault: {0}")]
    Walk(#[from] walkdir::Error),
}

/// A file that could not be read; the scan continues without it.
#[derive(Debug)]
pub struct ScanIssue {
    pub path: PathBuf,
    pub error: std::io::Error,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub notes: Vec<Note>,
    pub issues: Vec<ScanIssue>,
}

pub struct Vault {
    root: PathBuf,
}

impl Vault {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, VaultError> {
        let root = root.into();
        if !root.is_dir() {
            return Err(VaultError::NotADirectory(root));
        }
        Ok(Vault { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Parse every `.md` file, sorted by id. Unreadable files (bad UTF-8,
    /// permissions) are reported in [`Scan::issues`] instead of failing.
    pub fn scan(&self) -> Result<Scan, VaultError> {
        let mut scan = Scan::default();
        let walker = WalkDir::new(&self.root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !skipped(e));
        for entry in walker {
            let entry = entry?;
            if !entry.file_type().is_file() || !is_markdown(entry.path()) {
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(&self.root)
                .expect("walkdir yields paths under the root");
            match fs::read_to_string(entry.path()) {
                Ok(text) => scan.notes.push(parse_note(rel, &text)),
                Err(error) => scan.issues.push(ScanIssue {
                    path: entry.path().to_path_buf(),
                    error,
                }),
            }
        }
        scan.notes.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(scan)
    }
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
