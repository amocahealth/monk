//! A folder opened as a project (docs/adr/0026): its files are listed the
//! way `git` and ripgrep see them, so `target/`, `node_modules/` and other
//! ignored build output stay out of the file tree, the quick switcher and
//! search across files.

use std::fs;
use std::path::Path;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::{WalkBuilder, WalkState};

use crate::{FileEntry, FileKind, SKIP_DIRS, Scan, ScanIssue, Vault, attach, mtime_ms, slash};
use crate::{FileIndex, parse_note};

/// A project's file list stops at this many entries; the rest are left
/// out (a repository that big is best narrowed with `.ignore`).
pub const MAX_PROJECT_FILES: usize = 100_000;

/// Every folder and file under `root` that the ignore rules keep: each
/// folder's `.gitignore` and `.ignore`, `.git/info/exclude` and the user's
/// global git excludes. Dotfiles are listed (`.github/`, `.gitignore`), but
/// never `.git/` itself, Monk's or Obsidian's state, or `node_modules/`.
/// Sorted by path, case ignored; at most [`MAX_PROJECT_FILES`].
pub fn walk(root: &Path) -> Vec<FileEntry> {
    let mut out = Vec::new();
    let walker = WalkBuilder::new(root)
        .hidden(false)
        .follow_links(false)
        // A folder that is not (yet) a git repository still means its
        // `.gitignore`.
        .require_git(false)
        .filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_some_and(|t| t.is_dir())
                    && e.file_name()
                        .to_str()
                        .is_some_and(|n| SKIP_DIRS.contains(&n)))
        })
        .build();
    for entry in walker.flatten() {
        if entry.depth() == 0 {
            continue;
        }
        let Some(kind) = entry.file_type() else {
            continue;
        };
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let kind = if kind.is_dir() {
            FileKind::Folder
        } else if kind.is_file() {
            FileKind::of(rel)
        } else {
            continue;
        };
        out.push(FileEntry {
            path: slash(rel),
            kind,
        });
        if out.len() >= MAX_PROJECT_FILES {
            break;
        }
    }
    out.sort_by_key(|a| a.path.to_lowercase());
    out
}

/// Every file under `root` that [`walk`] keeps, read on several threads:
/// `visit` gets each file's path (relative, `/`-separated) and full path,
/// and returns `false` to stop the walk. For search across files.
pub fn each_file(root: &Path, visit: &(dyn Fn(&str, &Path) -> bool + Sync)) {
    let walker = WalkBuilder::new(root)
        .hidden(false)
        .follow_links(false)
        .require_git(false)
        .filter_entry(|e| {
            !(e.depth() > 0
                && e.file_type().is_some_and(|t| t.is_dir())
                && e.file_name()
                    .to_str()
                    .is_some_and(|n| SKIP_DIRS.contains(&n)))
        })
        .build_parallel();
    walker.run(|| {
        Box::new(|entry| {
            let Ok(entry) = entry else {
                return WalkState::Continue;
            };
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                return WalkState::Continue;
            }
            let Ok(rel) = entry.path().strip_prefix(root) else {
                return WalkState::Continue;
            };
            if visit(&slash(rel), entry.path()) {
                WalkState::Continue
            } else {
                WalkState::Quit
            }
        })
    });
}

/// The ignore rules of `root` itself (its `.gitignore`, `.ignore` and
/// `.git/info/exclude`), for the watcher: build output written into an
/// ignored folder is not a change worth a re-scan.
pub fn root_ignores(root: &Path) -> Gitignore {
    let mut b = GitignoreBuilder::new(root);
    for file in [".gitignore", ".ignore", ".git/info/exclude"] {
        let path = root.join(file);
        if path.is_file() {
            // A line that is not a valid glob is skipped, as git does.
            let _ = b.add(path);
        }
    }
    b.build().unwrap_or_else(|_| Gitignore::empty())
}

/// Whether `rel` (relative to the root) is ignored by `rules` or lies in an
/// ignored folder.
pub fn is_ignored(rules: &Gitignore, rel: &Path, is_dir: bool) -> bool {
    !rel.as_os_str().is_empty() && rules.matched_path_or_any_parents(rel, is_dir).is_ignore()
}

impl Vault {
    /// [`Vault::files`] of a project.
    pub(crate) fn project_files(&self) -> Vec<FileEntry> {
        walk(self.root())
    }

    /// [`Vault::scan`] of a project: its Markdown files are notes, the rest
    /// are files, both as [`walk`] lists them.
    pub(crate) fn project_scan(&self) -> Scan {
        let mut scan = Scan::default();
        for entry in walk(self.root()) {
            match entry.kind {
                FileKind::Folder => {}
                FileKind::Note => {
                    let path = self.root().join(&entry.path);
                    match fs::read_to_string(&path) {
                        Ok(text) => {
                            let mut note = parse_note(Path::new(&entry.path), &text);
                            note.mtime = mtime_ms(&path);
                            scan.notes.push(note);
                        }
                        Err(error) => scan.issues.push(ScanIssue { path, error }),
                    }
                }
                _ => scan.files.push(entry.path),
            }
        }
        scan.notes.sort_by(|a, b| a.id.cmp(&b.id));
        scan.files.sort();
        let files = FileIndex::new(scan.files.iter().cloned());
        for note in &mut scan.notes {
            attach(note, &files);
        }
        scan
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for f in files {
            let p = dir.path().join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        dir
    }

    #[test]
    fn the_listing_follows_gitignore_and_shows_dotfiles() {
        let dir = tree(&[
            "Cargo.toml",
            "src/main.rs",
            "target/debug/app",
            "web/node_modules/a/index.js",
            "web/dist/out.js",
            "web/.gitignore",
            ".github/workflows/ci.yml",
            ".git/config",
            "README.md",
        ]);
        fs::write(dir.path().join(".gitignore"), "/target\n").unwrap();
        fs::write(dir.path().join("web/.gitignore"), "dist/\n").unwrap();
        let paths: Vec<String> = walk(dir.path()).into_iter().map(|e| e.path).collect();
        assert_eq!(
            paths,
            [
                ".github",
                ".github/workflows",
                ".github/workflows/ci.yml",
                ".gitignore",
                "Cargo.toml",
                "README.md",
                "src",
                "src/main.rs",
                "web",
                "web/.gitignore",
            ]
        );
    }

    #[test]
    fn root_rules_tell_the_watcher_what_to_skip() {
        let dir = tree(&["src/lib.rs"]);
        fs::write(dir.path().join(".gitignore"), "target/\n*.log\n").unwrap();
        let rules = root_ignores(dir.path());
        assert!(is_ignored(&rules, Path::new("target/debug/x.d"), false));
        assert!(is_ignored(&rules, Path::new("build.log"), false));
        assert!(!is_ignored(&rules, Path::new("src/lib.rs"), false));
        assert!(!is_ignored(&rules, Path::new(""), true));
    }

    /// Every file under `root` with its bytes.
    fn contents(root: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<_> = walkdir::WalkDir::new(root)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| {
                let rel = slash(e.path().strip_prefix(root).unwrap());
                (rel, fs::read(e.path()).unwrap())
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn a_project_holds_only_the_users_edits() {
        let dir = tree(&["src/main.rs", "old.rs", "notes.md"]);
        let state = tempfile::tempdir().unwrap();
        let vault = Vault::open_project(dir.path(), state.path().join("p")).unwrap();
        assert!(vault.is_project());
        let mut expected = contents(dir.path());

        let (_, hash) = vault.read_text("src/main.rs").unwrap();
        let saved = vault
            .write_text("src/main.rs", Some(&hash), "fn main() {}\n")
            .unwrap();
        assert!(matches!(saved, crate::Saved::Written { .. }));
        let op = vault.plan_trash("old.rs").unwrap();
        assert_eq!(vault.apply_op(&op).unwrap(), crate::Applied::Written);

        expected.retain(|(p, _)| p != "old.rs");
        for (p, bytes) in &mut expected {
            if p == "src/main.rs" {
                *bytes = b"fn main() {}\n".to_vec();
            }
        }
        assert_eq!(contents(dir.path()), expected, "no .monk/ or .trash/ here");

        // The replaced version and the trashed file are in the state folder.
        let snaps = vault.history().of("src/main.rs").unwrap();
        assert_eq!(vault.history().read(&snaps[0].hash).unwrap(), b"x");
        let trash = vault.trash().unwrap();
        assert_eq!(trash[0].original, "old.rs");
        assert!(state.path().join("p/trash/old.rs").is_file());
        let back = vault.plan_restore("old.rs", None).unwrap();
        assert_eq!(vault.apply_op(&back).unwrap(), crate::Applied::Written);
        assert!(dir.path().join("old.rs").is_file());
    }

    #[test]
    fn each_file_visits_what_the_listing_keeps() {
        let dir = tree(&["a.rs", "b/c.rs", "target/x.rs"]);
        fs::write(dir.path().join(".gitignore"), "target\n").unwrap();
        let seen = std::sync::Mutex::new(Vec::new());
        each_file(dir.path(), &|rel, _| {
            seen.lock().unwrap().push(rel.to_owned());
            true
        });
        let mut seen = seen.into_inner().unwrap();
        seen.sort();
        assert_eq!(seen, [".gitignore", "a.rs", "b/c.rs"]);
    }
}
