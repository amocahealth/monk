//! Folders opened as projects (docs/adr/0026): a folder without `.monk/`
//! opens too, and Monk writes nothing into it but the user's own edits.
//! Its layout, bookmarks, history and trash live in the user's data folder,
//! under `projects/<BLAKE3 of its canonical path>/`.
//!
//! Workspace trust: language servers run code from the folder they serve
//! (build scripts, procedural macros), so they start only in a folder the
//! user trusted. The list is `trust.toml` in the user's config folder.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use monk_core::MONK_DIR;
use serde::{Deserialize, Serialize};

use crate::AppError;

/// The user's Monk data folder: `$MONK_DATA_DIR`, else
/// `$XDG_DATA_HOME/monk`, `%LOCALAPPDATA%\monk` on Windows,
/// `~/Library/Application Support/monk` on macOS, `~/.local/share/monk`.
pub fn data_dir() -> PathBuf {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(d) = env("MONK_DATA_DIR") {
        return d;
    }
    if let Some(d) = env("XDG_DATA_HOME") {
        return d.join("monk");
    }
    if cfg!(windows)
        && let Some(d) = env("LOCALAPPDATA")
    {
        return d.join("monk");
    }
    if cfg!(target_os = "macos")
        && let Some(h) = env("HOME")
    {
        return h.join("Library/Application Support/monk");
    }
    env("HOME")
        .map(|h| h.join(".local/share/monk"))
        .unwrap_or_else(|| std::env::temp_dir().join("monk"))
}

/// Whether `root` is a Monk vault (it holds `.monk/`), rather than a folder
/// that opens as a project.
pub fn is_vault(root: &Path) -> bool {
    root.join(MONK_DIR).is_dir()
}

/// Where Monk keeps the state of the project at `root`, under `data`
/// (normally [`data_dir`]): `projects/<BLAKE3 of the canonical path>`.
/// The same folder opened by another spelling of its path gets the same
/// state; a moved folder starts afresh.
pub fn state_dir_in(data: &Path, root: &Path) -> PathBuf {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let key = blake3::hash(canonical.to_string_lossy().as_bytes()).to_hex();
    data.join("projects").join(&key[..32])
}

/// [`state_dir_in`] the user's data folder.
pub fn state_dir(root: &Path) -> PathBuf {
    state_dir_in(&data_dir(), root)
}

/// Create the project's state folder and note which folder it belongs to
/// (`folder.txt`), for anyone looking in the data folder.
pub(crate) fn prepare(state: &Path, root: &Path) -> Result<(), AppError> {
    let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", state.display()));
    fs::create_dir_all(state).map_err(io)?;
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let note = state.join("folder.txt");
    let text = format!("{}\n", canonical.display());
    if fs::read_to_string(&note).ok().as_deref() != Some(text.as_str()) {
        fs::write(&note, text).map_err(io)?;
    }
    Ok(())
}

/// The trusted folders, in `<config>/trust.toml`.
#[derive(Debug, Clone)]
pub struct Trust {
    dir: PathBuf,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TrustFile {
    #[serde(default)]
    trusted: BTreeSet<PathBuf>,
}

impl Trust {
    /// The list in the config folder `dir` (normally
    /// [`crate::recent::config_dir`]).
    pub fn new(dir: impl Into<PathBuf>) -> Trust {
        Trust { dir: dir.into() }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("trust.toml")
    }

    fn load(&self) -> TrustFile {
        fs::read_to_string(self.file())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Every trusted folder.
    pub fn list(&self) -> Vec<PathBuf> {
        self.load().trusted.into_iter().collect()
    }

    /// Whether `root` is trusted: it, or a folder above it, is on the list.
    pub fn is_trusted(&self, root: &Path) -> bool {
        let Ok(root) = root.canonicalize() else {
            return false;
        };
        self.load().trusted.iter().any(|t| root.starts_with(t))
    }

    /// Trust `root`, or take it off the list.
    pub fn set(&self, root: &Path, trusted: bool) -> Result<(), AppError> {
        let root = root
            .canonicalize()
            .map_err(|e| AppError::Invalid(format!("{}: {e}", root.display())))?;
        let mut file = self.load();
        if trusted {
            file.trusted.insert(root);
        } else {
            file.trusted.remove(&root);
        }
        let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", self.dir.display()));
        fs::create_dir_all(&self.dir).map_err(io)?;
        let text = toml::to_string_pretty(&file).map_err(|e| AppError::Invalid(e.to_string()))?;
        let tmp = self.dir.join(".trust.toml.tmp");
        fs::write(&tmp, text).map_err(io)?;
        fs::rename(&tmp, self.file()).map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_has_one_state_folder_whatever_its_spelling() {
        let data = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir_all(root.join("src")).unwrap();
        let a = state_dir_in(data.path(), &root);
        let b = state_dir_in(data.path(), &root.join("src/.."));
        assert_eq!(a, b);
        assert!(a.starts_with(data.path().join("projects")));
        assert_ne!(a, state_dir_in(data.path(), &root.join("src")));
        prepare(&a, &root).unwrap();
        let noted = fs::read_to_string(a.join("folder.txt")).unwrap();
        assert_eq!(noted.trim(), root.canonicalize().unwrap().to_string_lossy());
        assert!(!is_vault(&root));
    }

    #[test]
    fn trust_covers_a_folder_and_what_is_inside_it() {
        let cfg = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("a/b");
        fs::create_dir_all(&inner).unwrap();
        let trust = Trust::new(cfg.path());
        assert!(!trust.is_trusted(dir.path()));
        trust.set(&dir.path().join("a"), true).unwrap();
        assert!(trust.is_trusted(&inner));
        assert!(!trust.is_trusted(dir.path()));
        assert_eq!(trust.list().len(), 1);
        trust.set(&dir.path().join("a"), false).unwrap();
        assert!(!trust.is_trusted(&inner));
        assert!(!trust.is_trusted(&dir.path().join("missing")));
    }
}
