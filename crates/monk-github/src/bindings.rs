//! Which GitHub account each folder uses: `github.toml` in the user's data
//! folder. Logins are personal, so they are kept out of the vault (whose
//! `.monk/config.toml` travels with git) and out of the project.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::GhError;

/// The account a folder is bound to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    /// `github.com`, or a GitHub Enterprise host.
    pub host: String,
    /// The account's login, without `@`.
    pub login: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct BindingsFile {
    /// Canonical folder path to its account.
    #[serde(default)]
    folders: BTreeMap<PathBuf, Binding>,
}

/// The bindings file.
#[derive(Debug, Clone)]
pub struct Bindings {
    file: PathBuf,
}

impl Bindings {
    /// The bindings in `file`.
    pub fn new(file: impl Into<PathBuf>) -> Bindings {
        Bindings { file: file.into() }
    }

    /// `<data dir>/github.toml` ([`monk_core::paths::data_dir`]).
    pub fn in_data_dir() -> Bindings {
        Bindings::new(monk_core::paths::data_dir().join("github.toml"))
    }

    /// The file.
    pub fn path(&self) -> &Path {
        &self.file
    }

    fn err(&self, why: impl ToString) -> GhError {
        GhError::Bindings {
            path: self.file.clone(),
            why: why.to_string(),
        }
    }

    fn load(&self) -> Result<BindingsFile, GhError> {
        match fs::read_to_string(&self.file) {
            Ok(text) => toml::from_str(&text).map_err(|e| self.err(e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BindingsFile::default()),
            Err(e) => Err(self.err(e)),
        }
    }

    /// Every bound folder.
    pub fn list(&self) -> Result<Vec<(PathBuf, Binding)>, GhError> {
        Ok(self.load()?.folders.into_iter().collect())
    }

    /// The binding that holds for `folder`: its own, else the nearest
    /// folder above it that has one (so `~/work` can cover every vault
    /// in it). With the folder it was set on.
    pub fn get(&self, folder: &Path) -> Result<Option<(PathBuf, Binding)>, GhError> {
        let folder = canonical(folder);
        Ok(self
            .load()?
            .folders
            .into_iter()
            .filter(|(f, _)| folder.starts_with(f))
            .max_by_key(|(f, _)| f.components().count()))
    }

    /// Bind `folder` to an account, or (`None`) remove its own binding.
    pub fn set(&self, folder: &Path, binding: Option<Binding>) -> Result<(), GhError> {
        let folder = folder
            .canonicalize()
            .map_err(|e| self.err(format!("{}: {e}", folder.display())))?;
        let mut file = self.load()?;
        match binding {
            Some(b) => file.folders.insert(folder, b),
            None => file.folders.remove(&folder),
        };
        let dir = self.file.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir).map_err(|e| self.err(e))?;
        let text = toml::to_string_pretty(&file).map_err(|e| self.err(e))?;
        let tmp = dir.join(".github.toml.tmp");
        fs::write(&tmp, text).map_err(|e| self.err(e))?;
        fs::rename(&tmp, &self.file).map_err(|e| self.err(e))
    }
}

fn canonical(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(login: &str) -> Binding {
        Binding {
            host: "github.com".into(),
            login: login.into(),
        }
    }

    #[test]
    fn the_nearest_binding_holds_and_clearing_falls_back() {
        let data = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        let work = tree.path().join("work");
        let vault = work.join("notes");
        fs::create_dir_all(&vault).unwrap();
        let store = Bindings::new(data.path().join("sub/github.toml"));
        assert!(store.get(&vault).unwrap().is_none());

        store.set(&work, Some(b("work-me"))).unwrap();
        let (on, got) = store.get(&vault).unwrap().unwrap();
        assert_eq!((on, got), (work.canonicalize().unwrap(), b("work-me")));

        store.set(&vault, Some(b("me"))).unwrap();
        assert_eq!(
            store
                .get(&vault.join("..").join("notes"))
                .unwrap()
                .unwrap()
                .1,
            b("me")
        );
        assert_eq!(store.list().unwrap().len(), 2);

        store.set(&vault, None).unwrap();
        assert_eq!(store.get(&vault).unwrap().unwrap().1, b("work-me"));
        assert!(store.get(tree.path()).unwrap().is_none());
    }

    #[test]
    fn a_broken_file_is_an_error_not_an_empty_list() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join("github.toml");
        fs::write(&file, "folders = 3").unwrap();
        assert!(Bindings::new(&file).get(data.path()).is_err());
    }
}
