//! The example vaults built into the app (`examples/` in the repository),
//! for the welcome screen's **Load example**. An example is never opened in
//! place: it is copied into a folder of its own, `<data dir>/examples/<id>`
//! by default, made a vault there, and that copy is what opens. A copy that
//! exists already opens as it is, with the user's changes.

use std::path::{Component, Path, PathBuf};

use crate::AppError;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/examples.rs"));
}

/// An example vault built into the app.
#[derive(Debug)]
pub struct Example {
    /// Its folder in `examples/`, and the name of its copy.
    pub id: &'static str,
    /// The name shown on its button.
    pub title: &'static str,
    /// What it holds, one sentence.
    pub about: &'static str,
    files: &'static [(&'static str, &'static [u8])],
}

/// Every example, in the order the welcome screen shows them.
pub const ALL: &[Example] = &[Example {
    id: "research-vault",
    title: "Research example",
    about: "Sleep and memory across neuroscience and machine learning: sources with \
            real DOIs, claims, evidence for and against, hypotheses, an experiment \
            and concepts that bridge the two fields (docs/research.md).",
    files: embedded::RESEARCH_VAULT,
}];

/// The example named `id`.
pub fn by_id(id: &str) -> Option<&'static Example> {
    ALL.iter().find(|e| e.id == id)
}

/// Where [`Example::install`] put the copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The vault's folder.
    pub path: PathBuf,
    /// False when a copy was there already and was left as it was.
    pub fresh: bool,
}

impl Example {
    /// Its files: vault-relative paths (`/`-separated) and their bytes.
    pub fn files(&self) -> &'static [(&'static str, &'static [u8])] {
        self.files
    }

    /// Where its copy goes unless told otherwise: `<data dir>/examples/<id>`.
    pub fn default_dir(&self) -> PathBuf {
        monk_core::paths::data_dir().join("examples").join(self.id)
    }

    /// Copy the example to `dest` and make it a vault there. Only a folder
    /// that does not exist yet is written: the files go into a new folder
    /// beside it, which is renamed into place when complete. A `dest` that
    /// is a vault already is left untouched and reported (`fresh: false`);
    /// any other existing `dest` is refused.
    pub fn install(&self, dest: &Path) -> Result<Installed, AppError> {
        if dest.exists() {
            if dest.join(monk_core::MONK_DIR).join("config.toml").is_file() {
                return Ok(Installed {
                    path: dest.to_path_buf(),
                    fresh: false,
                });
            }
            return Err(AppError::Invalid(format!(
                "{} exists and is not a vault; move it away to load the example there",
                dest.display()
            )));
        }
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| AppError::Invalid(format!("{} has no parent folder", dest.display())))?;
        let io =
            |path: &Path, e: std::io::Error| AppError::Invalid(format!("{}: {e}", path.display()));
        std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
        let name = dest.file_name().unwrap_or_default().to_string_lossy();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let part = parent.join(format!(".{name}.part-{}-{stamp}", std::process::id()));
        let made = self.write_into(&part).and_then(|()| {
            crate::init_vault(&part)?;
            std::fs::rename(&part, dest).map_err(|e| io(dest, e))
        });
        if let Err(e) = made {
            // Only the half-made folder this call created goes.
            _ = std::fs::remove_dir_all(&part);
            return Err(e);
        }
        Ok(Installed {
            path: dest.to_path_buf(),
            fresh: true,
        })
    }

    fn write_into(&self, root: &Path) -> Result<(), AppError> {
        let io =
            |path: &Path, e: std::io::Error| AppError::Invalid(format!("{}: {e}", path.display()));
        std::fs::create_dir(root).map_err(|e| io(root, e))?;
        for (rel, bytes) in self.files {
            let rel = Path::new(rel);
            if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
                return Err(AppError::Invalid(format!(
                    "the example has a file outside its folder: {}",
                    rel.display()
                )));
            }
            let path = root.join(rel);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
            }
            std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(id)
    }

    #[test]
    fn every_example_holds_every_file_of_its_folder() {
        for ex in ALL {
            let mut on_disk = Vec::new();
            let root = source(ex.id);
            let mut stack = vec![root.clone()];
            while let Some(dir) = stack.pop() {
                for e in std::fs::read_dir(dir).unwrap().flatten() {
                    if e.file_type().unwrap().is_dir() {
                        stack.push(e.path());
                    } else {
                        let rel = e.path().strip_prefix(&root).unwrap().to_path_buf();
                        on_disk.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            on_disk.sort();
            let built: Vec<&str> = ex.files().iter().map(|(p, _)| *p).collect();
            assert_eq!(built, on_disk, "{}", ex.id);
            for (rel, bytes) in ex.files() {
                assert_eq!(*bytes, std::fs::read(root.join(rel)).unwrap(), "{rel}");
            }
            assert!(by_id(ex.id).is_some());
        }
    }

    #[test]
    fn the_research_example_installs_as_a_vault_that_scans() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("examples").join("research-vault");
        let ex = by_id("research-vault").unwrap();
        let got = ex.install(&dest).unwrap();
        assert_eq!(
            got,
            Installed {
                path: dest.clone(),
                fresh: true
            }
        );
        assert!(dest.join(".monk/config.toml").is_file());
        assert!(dest.join(".monk/types/Claim.toml").is_file());
        assert!(dest.join("library.bib").is_file());
        // The example's own Welcome note, not the one a new vault gets.
        let welcome = std::fs::read_to_string(dest.join("Welcome.md")).unwrap();
        assert_eq!(
            welcome.as_bytes(),
            std::fs::read(source(ex.id).join("Welcome.md")).unwrap()
        );
        // No half-made folder is left beside it.
        let beside: Vec<_> = std::fs::read_dir(dest.parent().unwrap())
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(beside.len(), 1);
        let scan = monk_vault::Vault::open(&dest).unwrap().scan().unwrap();
        assert!(scan.notes.len() > 50, "{} notes", scan.notes.len());
    }

    #[test]
    fn a_copy_there_already_is_kept_and_a_plain_folder_refused() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("research-vault");
        let ex = &ALL[0];
        ex.install(&dest).unwrap();
        std::fs::write(dest.join("Welcome.md"), "mine").unwrap();
        let again = ex.install(&dest).unwrap();
        assert!(!again.fresh);
        assert_eq!(
            std::fs::read_to_string(dest.join("Welcome.md")).unwrap(),
            "mine"
        );

        let plain = dir.path().join("plain");
        std::fs::create_dir(&plain).unwrap();
        std::fs::write(plain.join("x.md"), "x").unwrap();
        assert!(ex.install(&plain).is_err());
        assert_eq!(std::fs::read_to_string(plain.join("x.md")).unwrap(), "x");
        assert!(!plain.join(".monk").exists());
    }
}
