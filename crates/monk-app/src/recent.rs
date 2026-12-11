//! The vaults this user has opened, newest first, kept in the user's config
//! folder (not in any vault): `$XDG_CONFIG_HOME/monk/recent.json`,
//! `%APPDATA%\monk\recent.json` on Windows, `~/Library/Application
//! Support/monk/recent.json` on macOS. `$MONK_CONFIG_DIR` overrides the
//! folder. Deep links may only open a vault on this list.

use std::fs;
use std::path::{Path, PathBuf};

use monk_core::MONK_DIR;
use serde::{Deserialize, Serialize};

use crate::AppError;

/// How many vaults are remembered.
pub const KEEP: usize = 20;

/// A vault opened before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentVault {
    /// Absolute, symlinks resolved.
    pub path: PathBuf,
    /// The folder's name, which deep links use.
    pub name: String,
    /// When it was last opened (RFC 3339).
    pub opened: String,
}

impl RecentVault {
    /// Whether it is still a vault (the folder may have moved).
    pub fn exists(&self) -> bool {
        self.path.join(MONK_DIR).is_dir()
    }
}

/// The user's Monk config folder.
pub fn config_dir() -> PathBuf {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(d) = env("MONK_CONFIG_DIR") {
        return d;
    }
    if let Some(d) = env("XDG_CONFIG_HOME") {
        return d.join("monk");
    }
    if cfg!(windows)
        && let Some(d) = env("APPDATA")
    {
        return d.join("monk");
    }
    if cfg!(target_os = "macos")
        && let Some(h) = env("HOME")
    {
        return h.join("Library/Application Support/monk");
    }
    env("HOME")
        .map(|h| h.join(".config/monk"))
        .unwrap_or_else(|| std::env::temp_dir().join("monk"))
}

/// The list in `dir` (normally [`config_dir`]).
#[derive(Debug, Clone)]
pub struct Recent {
    dir: PathBuf,
}

impl Recent {
    /// The list in `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Recent {
        Recent { dir: dir.into() }
    }

    /// The list in the user's config folder.
    pub fn user() -> Recent {
        Recent::new(config_dir())
    }

    /// The config folder the list lives in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self) -> PathBuf {
        self.dir.join("recent.json")
    }

    /// Newest first. A missing or unreadable file is an empty list.
    pub fn list(&self) -> Vec<RecentVault> {
        fs::read(self.file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Put `root` first (it was just opened).
    pub fn touch(&self, root: &Path) -> Result<(), AppError> {
        let path = canonical(root)?;
        let name = path
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        let mut list = self.list();
        list.retain(|v| v.path != path);
        list.insert(
            0,
            RecentVault {
                path,
                name,
                opened: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            },
        );
        list.truncate(KEEP);
        self.save(&list)
    }

    /// Take `root` off the list (the vault itself is untouched).
    pub fn forget(&self, root: &Path) -> Result<(), AppError> {
        let path = canonical(root).unwrap_or_else(|_| root.to_path_buf());
        let mut list = self.list();
        list.retain(|v| v.path != path && v.path != root);
        self.save(&list)
    }

    /// A vault on the list named by its folder name (case ignored; only if
    /// one vault has it) or by its path.
    pub fn find(&self, key: &str) -> Option<RecentVault> {
        let list = self.list();
        let as_path = Path::new(key);
        if as_path.is_absolute() {
            let path = canonical(as_path).ok()?;
            return list.into_iter().find(|v| v.path == path);
        }
        let mut named = list
            .into_iter()
            .filter(|v| v.name.eq_ignore_ascii_case(key));
        match (named.next(), named.next()) {
            (Some(v), None) => Some(v),
            _ => None,
        }
    }

    fn save(&self, list: &[RecentVault]) -> Result<(), AppError> {
        fs::create_dir_all(&self.dir).map_err(io)?;
        let tmp = self.dir.join(".recent.json.tmp");
        let body = serde_json::to_vec_pretty(list).map_err(|e| AppError::Invalid(e.to_string()))?;
        fs::write(&tmp, body).map_err(io)?;
        fs::rename(&tmp, self.file()).map_err(io)
    }
}

fn canonical(p: &Path) -> Result<PathBuf, AppError> {
    fs::canonicalize(p).map_err(|e| AppError::Invalid(format!("{}: {e}", p.display())))
}

fn io(e: std::io::Error) -> AppError {
    AppError::Invalid(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(root: &Path, name: &str) -> PathBuf {
        let p = root.join(name);
        fs::create_dir_all(p.join(MONK_DIR)).unwrap();
        p
    }

    #[test]
    fn newest_first_deduplicated_and_found_by_name_or_path() {
        let dir = tempfile::tempdir().unwrap();
        let recent = Recent::new(dir.path().join("cfg"));
        assert!(recent.list().is_empty());
        let a = vault(dir.path(), "Notes");
        let b = vault(dir.path(), "Work");
        recent.touch(&a).unwrap();
        recent.touch(&b).unwrap();
        recent.touch(&a).unwrap();
        let names: Vec<String> = recent.list().into_iter().map(|v| v.name).collect();
        assert_eq!(names, ["Notes", "Work"]);
        assert!(recent.list().iter().all(RecentVault::exists));

        assert_eq!(
            recent.find("notes").unwrap().path,
            fs::canonicalize(&a).unwrap()
        );
        assert_eq!(
            recent.find(b.to_str().unwrap()).unwrap().name,
            "Work",
            "by path"
        );
        assert!(recent.find("Elsewhere").is_none());
        // Two vaults with one name: the name alone is not enough.
        let c = vault(&dir.path().join("other"), "Notes");
        recent.touch(&c).unwrap();
        assert!(recent.find("Notes").is_none());
        assert!(recent.find(c.to_str().unwrap()).is_some());

        recent.forget(&a).unwrap();
        assert_eq!(recent.list().len(), 2);
        for i in 0..KEEP + 5 {
            recent.touch(&vault(dir.path(), &format!("v{i}"))).unwrap();
        }
        assert_eq!(recent.list().len(), KEEP);
    }
}
