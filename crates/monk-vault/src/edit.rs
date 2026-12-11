//! The only code that writes notes. See docs/adr/0005: every change is a
//! [`Patch`] that is shown first, applied only if the file still has the
//! hash it was computed from, and written atomically.

use std::fs;
use std::path::{Path, PathBuf};

use crate::Vault;
#[cfg(test)]
use crate::diff::DiffLine;
use crate::diff::{Hunk, line_diff};

/// Why a change could not be planned or written.
#[derive(Debug, thiserror::Error)]
pub enum EditError {
    /// Reading or writing a file failed.
    #[error("cannot edit {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The path is outside the vault, or not a file type Monk may write.
    #[error("refusing to edit {0}: not a note or text file inside the folder")]
    OutsideVault(String),
    /// A move, trash or restore that cannot be planned (target taken, not a
    /// file, ...). Nothing was written.
    #[error("{0}")]
    Refused(String),
    /// The snapshot taken before a write failed, so nothing was written.
    #[error(transparent)]
    History(#[from] crate::history::HistoryError),
}

/// A proposed change to one note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    /// Vault-relative path, `/`-separated.
    pub path: String,
    /// BLAKE3 hex of the text the patch was computed from.
    pub base_hash: String,
    /// The note's whole text after the change.
    pub new_text: String,
    /// What changes, for the preview.
    pub hunks: Vec<Hunk>,
}

impl Patch {
    /// Build a patch from the old and new text of a note.
    pub fn new(path: &str, old_text: &str, new_text: String) -> Self {
        Patch {
            path: path.to_owned(),
            base_hash: blake3::hash(old_text.as_bytes()).to_hex().to_string(),
            hunks: line_diff(old_text, &new_text),
            new_text,
        }
    }

    /// Lines added and lines removed, as `(added, removed)`.
    pub fn counts(&self) -> (usize, usize) {
        self.hunks
            .iter()
            .map(Hunk::counts)
            .fold((0, 0), |(a, r), (x, y)| (a + x, r + y))
    }
}

/// What applying a patch or file op did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// Written to disk.
    Written,
    /// Not written, and why (e.g. the file changed since the patch was made).
    Skipped(String),
}

/// Result of a user save ([`Vault::write_text`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Saved {
    /// Written; `hash` is the BLAKE3 of the new content.
    Written {
        /// BLAKE3 hex of the new content.
        hash: String,
    },
    /// Not written: the file is not what the caller last read. `current` is
    /// its hash now, or `None` if it no longer exists.
    Conflict {
        /// BLAKE3 hex of the file now; `None` if it no longer exists.
        current: Option<String>,
    },
}

/// A reviewed change to which files exist, as opposed to their text. Planned
/// by [`Vault::plan_move`], [`Vault::plan_trash`] and [`Vault::plan_restore`],
/// written by [`Vault::apply_op`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOp {
    /// Move or rename `from` to `to` (vault-relative).
    Move {
        /// Vault path the file is at now.
        from: String,
        /// Vault path it moves to.
        to: String,
        /// BLAKE3 hex of the file when the move was planned.
        base_hash: String,
    },
    /// Move `path` into the vault's `.trash/` folder, at `trashed` (relative
    /// to `.trash/`).
    Trash {
        /// Vault path of the file.
        path: String,
        /// Where it goes, relative to `.trash/`.
        trashed: String,
        /// BLAKE3 hex of the file when the trash was planned.
        base_hash: String,
    },
    /// Move `.trash/<trashed>` back into the vault at `to`.
    Restore {
        /// Where the file is, relative to `.trash/`.
        trashed: String,
        /// Vault path it goes back to.
        to: String,
        /// BLAKE3 hex of the trashed file when the restore was planned.
        base_hash: String,
    },
    /// Write `content` at `path`: create the file when `base_hash` is
    /// `None` (never replacing one), else replace it if it still has
    /// `base_hash`. Any file type, and the settings that sync with a vault
    /// ([`Vault::may_sync`]); brings in changes made elsewhere (a git pull,
    /// a conflict copy, docs/adr/0010).
    Put {
        /// Vault path to write.
        path: String,
        /// BLAKE3 hex of the file it replaces; `None` to create a new file.
        base_hash: Option<String>,
        /// The bytes to write.
        content: Vec<u8>,
    },
}

/// Obsidian's trash folder, at the vault root.
pub const TRASH_DIR: &str = ".trash";

/// File types the app may write: notes, `.base` views and `.canvas` boards.
pub const EDITABLE: &[&str] = &["md", "base", "canvas"];

impl Vault {
    /// Write `patch` if, and only if, the file still has `patch.base_hash`.
    pub fn apply_patch(&self, patch: &Patch) -> Result<Applied, EditError> {
        let path = self.note_path(&patch.path)?;
        let current = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Applied::Skipped("the file no longer exists".into()));
            }
            Err(e) => return Err(io_err(&path, e)),
        };
        if hash_bytes(&current) != patch.base_hash {
            return Ok(Applied::Skipped(
                "the file changed since the fix was computed; run the command again".into(),
            ));
        }
        self.history().snapshot(&patch.path, &current, "patch")?;
        atomic_replace(&path, patch.new_text.as_bytes())?;
        Ok(Applied::Written)
    }

    /// Remove the folder `rel` and the folders inside it, deepest first,
    /// where they are empty; a folder that still holds anything stays.
    /// Nothing is lost, so nothing goes to `.trash/`. Returns the removed
    /// folders, vault-relative.
    pub fn remove_empty_folders(&self, rel: &str) -> Result<Vec<String>, EditError> {
        let rel = rel.trim_matches('/');
        let root = self.vault_path(rel, None)?;
        if !root.is_dir() || root.is_symlink() {
            return Ok(Vec::new());
        }
        let mut removed = Vec::new();
        for entry in walkdir::WalkDir::new(&root)
            .follow_links(false)
            .contents_first(true)
        {
            let entry = entry.map_err(|e| EditError::Io {
                path: root.clone(),
                source: e.into(),
            })?;
            if !entry.file_type().is_dir() {
                continue;
            }
            match fs::remove_dir(entry.path()) {
                Ok(()) => {
                    let inner = entry
                        .path()
                        .strip_prefix(self.root())
                        .expect("walkdir yields paths under the root");
                    removed.push(
                        inner
                            .components()
                            .map(|c| c.as_os_str().to_string_lossy())
                            .collect::<Vec<_>>()
                            .join("/"),
                    );
                }
                Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {}
                Err(e) => return Err(io_err(entry.path(), e)),
            }
        }
        Ok(removed)
    }

    /// Carry out a planned [`FileOp`] if, and only if, the source still has
    /// the planned hash and the destination is still free. A move never
    /// replaces a file.
    pub fn apply_op(&self, op: &FileOp) -> Result<Applied, EditError> {
        let (from, to, base_hash) = match op {
            FileOp::Put {
                path,
                base_hash,
                content,
            } => return self.put(path, base_hash.as_deref(), content, "sync"),
            FileOp::Move {
                from,
                to,
                base_hash,
            } => (
                self.vault_path(from, None)?,
                self.vault_path(to, None)?,
                base_hash,
            ),
            FileOp::Trash {
                path,
                trashed,
                base_hash,
            } => (
                self.synced_path(path)?,
                self.trash_path(trashed)?,
                base_hash,
            ),
            FileOp::Restore {
                trashed,
                to,
                base_hash,
            } => (self.trash_path(trashed)?, self.synced_path(to)?, base_hash),
        };
        let current = match fs::read(&from) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Applied::Skipped("the file no longer exists".into()));
            }
            Err(e) => return Err(io_err(&from, e)),
        };
        if &hash_bytes(&current) != base_hash {
            return Ok(Applied::Skipped(
                "the file changed since the move was planned; run the command again".into(),
            ));
        }
        // Text files only: an attachment can be large, and the trash keeps it.
        match op {
            FileOp::Move { from, .. } if is_editable(from) => {
                self.history().snapshot(from, &current, "move")?;
            }
            FileOp::Trash { path, .. } if is_editable(path) => {
                self.history().snapshot(path, &current, "trash")?;
            }
            _ => {}
        }
        if !move_no_replace(&from, &to)? {
            return Ok(Applied::Skipped(format!(
                "{} exists now; nothing was moved",
                to.display()
            )));
        }
        if let FileOp::Trash { path, trashed, .. } = op {
            // The file is safe in `.trash/` already; a lost log line only
            // means `restore` falls back to the mirrored path.
            if let Err(e) = crate::files::log_trashed(self, path, trashed) {
                return Ok(Applied::Skipped(format!(
                    "moved to {TRASH_DIR}/{trashed}, but could not log it: {e}"
                )));
            }
        }
        Ok(Applied::Written)
    }

    /// [`FileOp::Put`]: create or hash-checked replace, atomic, the old
    /// version of a text file saved to the history first.
    fn put(
        &self,
        rel: &str,
        base_hash: Option<&str>,
        content: &[u8],
        reason: &str,
    ) -> Result<Applied, EditError> {
        let path = self.synced_path(rel)?;
        let old = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(io_err(&path, e)),
        };
        match (old, base_hash) {
            (None, None) => match create_new(&path, content) {
                Ok(()) => Ok(Applied::Written),
                Err(EditError::Io { source, .. })
                    if source.kind() == std::io::ErrorKind::AlreadyExists =>
                {
                    Ok(Applied::Skipped(format!(
                        "{rel} exists now; nothing was written"
                    )))
                }
                Err(e) => Err(e),
            },
            (Some(_), None) => Ok(Applied::Skipped(format!(
                "{rel} exists now; nothing was written"
            ))),
            (None, Some(_)) => Ok(Applied::Skipped("the file no longer exists".into())),
            (Some(old), Some(hash)) if hash_bytes(&old) == hash => {
                if is_editable(rel) || crate::is_text_name(Path::new(rel)) {
                    self.history().snapshot(rel, &old, reason)?;
                }
                atomic_replace(&path, content)?;
                Ok(Applied::Written)
            }
            (Some(_), Some(_)) => Ok(Applied::Skipped(
                "the file changed since the change was planned; run the command again".into(),
            )),
        }
    }

    /// Replace the text of `rel`, which must still hash to `base_hash`, for
    /// a replace across files the user has reviewed: atomic, the old
    /// version saved to the history first (reason `replace`).
    pub fn replace(&self, rel: &str, base_hash: &str, text: &str) -> Result<Applied, EditError> {
        self.text_path(rel)?;
        self.put(rel, Some(base_hash), text.as_bytes(), "replace")
    }

    /// Whether Monk may write `rel` for a sync: any path in the vault
    /// (`Vault::vault_path`), plus the settings that travel with it,
    /// `.obsidian/` and Monk's shared config (`.monk/config.toml`,
    /// `.monk/.gitignore`, `.monk/types/`, `.monk/snippets/`). Never `.git/`,
    /// `.trash/` or Monk's local state (graph, history, views).
    pub fn may_sync(&self, rel: &str) -> bool {
        self.synced_path(rel).is_ok()
    }

    /// Absolute path for [`Vault::may_sync`].
    pub(crate) fn synced_path(&self, rel: &str) -> Result<PathBuf, EditError> {
        if let Ok(path) = self.vault_path(rel, None) {
            return Ok(path);
        }
        let refuse = || EditError::OutsideVault(rel.to_owned());
        let rel_path = Path::new(rel);
        if !rel_path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err(refuse());
        }
        let parts: Vec<&str> = rel.split('/').collect();
        let shared = match parts[..] {
            [".obsidian", _, ..] => true,
            [monk, "config.toml" | ".gitignore"] => monk == monk_core::MONK_DIR,
            [monk, "types" | "snippets", _, ..] => monk == monk_core::MONK_DIR,
            _ => false,
        };
        if !shared {
            return Err(refuse());
        }
        let path = self.root().join(rel_path);
        if !self.stays_inside(&path)? {
            return Err(refuse());
        }
        Ok(path)
    }

    /// Absolute path of a file inside `.trash/`, refusing anything that
    /// would leave it.
    pub(crate) fn trash_path(&self, trashed: &str) -> Result<PathBuf, EditError> {
        let refuse = || EditError::OutsideVault(format!("{TRASH_DIR}/{trashed}"));
        let rel = Path::new(trashed);
        if rel.as_os_str().is_empty()
            || !rel
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err(refuse());
        }
        let path = self.trash_dir().join(rel);
        let inside = if self.is_project() {
            // A project's trash is Monk's own folder, outside the project.
            fs::create_dir_all(self.trash_dir()).map_err(|e| io_err(self.trash_dir(), e))?;
            under(self.trash_dir(), &path)?
        } else {
            self.stays_inside(&path)?
        };
        if !inside {
            return Err(refuse());
        }
        Ok(path)
    }

    /// A file's text and hash, for an editor: [`EDITABLE`] types, and text
    /// files the code editor opens ([`crate::is_text_name`]) up to
    /// [`crate::MAX_TEXT_BYTES`], if they are UTF-8.
    pub fn read_text(&self, rel: &str) -> Result<(String, String), EditError> {
        let path = self.text_path(rel)?;
        let code = !is_editable(rel);
        if code {
            let len = fs::metadata(&path).map_err(|e| io_err(&path, e))?.len();
            if len > crate::MAX_TEXT_BYTES {
                return Err(EditError::Refused(format!(
                    "{rel} is {} MB, too big to edit here",
                    len / (1024 * 1024)
                )));
            }
        }
        let bytes = fs::read(&path).map_err(|e| io_err(&path, e))?;
        let text = String::from_utf8(bytes)
            .ok()
            .filter(|t| !code || !t.contains('\0'))
            .ok_or_else(|| EditError::Refused(format!("{rel} is not UTF-8 text")))?;
        let hash = hash_bytes(text.as_bytes());
        Ok((text, hash))
    }

    /// The path of a file the editors may read and write.
    fn text_path(&self, rel: &str) -> Result<PathBuf, EditError> {
        if is_editable(rel) {
            self.vault_path(rel, Some(EDITABLE))
        } else if crate::is_text_name(Path::new(rel)) {
            self.vault_path(rel, None)
        } else {
            Err(EditError::OutsideVault(rel.to_owned()))
        }
    }

    /// Any file inside the vault (an attachment such as a PDF), but nothing
    /// under `.monk/`, `.git/` or the other skipped folders.
    pub fn read_bytes(&self, rel: &str) -> Result<Vec<u8>, EditError> {
        let path = self.vault_path(rel, None)?;
        fs::read(&path).map_err(|e| io_err(&path, e))
    }

    /// The absolute path of a file inside the vault, with the same checks
    /// as [`Vault::read_bytes`], for a reader that streams the file (a
    /// video's byte ranges). Never used to write.
    pub fn file_path(&self, rel: &str) -> Result<PathBuf, EditError> {
        self.vault_path(rel, None)
    }

    /// A save the user made (editor, view cell, canvas, capture). Writes only
    /// if the file still has `base_hash`; with `base_hash = None` it creates
    /// the file and fails if one already exists. Atomic either way. The
    /// version it replaces goes to the history first (reason `save`), with
    /// one exception so typing does not flood the history: a version this
    /// process saved itself is skipped while the note has a snapshot younger
    /// than the save interval ([`Vault::with_save_interval`]). A version
    /// written by anything else is always kept.
    pub fn write_text(
        &self,
        rel: &str,
        base_hash: Option<&str>,
        text: &str,
    ) -> Result<Saved, EditError> {
        let path = self.text_path(rel)?;
        let old = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(io_err(&path, e)),
        };
        let current = old.as_deref().map(hash_bytes);
        if current.as_deref() != base_hash {
            return Ok(Saved::Conflict { current });
        }
        let mut own = self.own_saves.lock().unwrap_or_else(|e| e.into_inner());
        match old {
            Some(old) => {
                let ours = current.is_some() && own.get(rel) == current.as_ref();
                let interval = if ours { self.save_interval_ms } else { 0 };
                self.history()
                    .snapshot_unless_recent(rel, &old, "save", interval)?;
                atomic_replace(&path, text.as_bytes())?;
            }
            None => create_new(&path, text.as_bytes())?,
        }
        let hash = hash_bytes(text.as_bytes());
        own.insert(rel.to_owned(), hash.clone());
        Ok(Saved::Written { hash })
    }

    /// Create a new note named after `title` in `folder` (created if
    /// needed), adding ` 1`, ` 2`, ... if the name is taken. Returns its
    /// vault-relative path.
    pub fn create_note(&self, folder: &str, title: &str, text: &str) -> Result<String, EditError> {
        self.create_file(folder, title, "md", text)
    }

    /// Like [`Vault::create_note`] for any [`EDITABLE`] extension.
    pub fn create_file(
        &self,
        folder: &str,
        title: &str,
        ext: &str,
        text: &str,
    ) -> Result<String, EditError> {
        let folder = folder.trim_matches('/');
        let stem = file_stem_for(title);
        for n in 0..1000 {
            let name = match n {
                0 => format!("{stem}.{ext}"),
                n => format!("{stem} {n}.{ext}"),
            };
            let rel = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            let path = self.vault_path(&rel, Some(EDITABLE))?;
            match create_new(&path, text.as_bytes()) {
                Ok(()) => return Ok(rel),
                Err(EditError::Io { source, .. })
                    if source.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(EditError::OutsideVault(format!(
            "{folder}/{stem}: no free name"
        )))
    }

    /// Absolute path of a vault-relative note path, refusing anything that
    /// would leave the vault or is not a Markdown file.
    pub(crate) fn note_path(&self, rel: &str) -> Result<PathBuf, EditError> {
        self.vault_path(rel, Some(&["md"]))
    }

    /// Absolute path of a vault-relative path. Refuses `..`, absolute
    /// paths, Monk's and other apps' state folders, symlinks that lead out
    /// of the vault, and (when `exts` is given) other file types.
    pub(crate) fn vault_path(
        &self,
        rel: &str,
        exts: Option<&[&str]>,
    ) -> Result<PathBuf, EditError> {
        let refuse = || EditError::OutsideVault(rel.to_owned());
        let rel_path = Path::new(rel);
        let mut parts = rel_path.components().peekable();
        if parts.peek().is_none() {
            return Err(refuse());
        }
        for (i, c) in rel_path.components().enumerate() {
            let std::path::Component::Normal(name) = c else {
                return Err(refuse());
            };
            if i == 0 && name.to_str().is_some_and(|n| crate::SKIP_DIRS.contains(&n)) {
                return Err(refuse());
            }
        }
        if let Some(exts) = exts {
            let ok = rel_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)));
            if !ok {
                return Err(refuse());
            }
        }
        let path = self.root().join(rel_path);
        if !self.stays_inside(&path)? {
            return Err(refuse());
        }
        Ok(path)
    }

    /// Whether the deepest existing ancestor of `path` resolves inside the
    /// vault (no symlink leads out).
    pub(crate) fn stays_inside(&self, path: &Path) -> Result<bool, EditError> {
        under(self.root(), path)
    }
}

/// Whether the deepest existing ancestor of `path` resolves inside `base`.
fn under(base: &Path, path: &Path) -> Result<bool, EditError> {
    let base = base.canonicalize().map_err(|e| io_err(base, e))?;
    let mut probe = path;
    while !probe.exists() {
        match probe.parent() {
            Some(parent) => probe = parent,
            None => return Ok(false),
        }
    }
    let real = probe.canonicalize().map_err(|e| io_err(probe, e))?;
    Ok(real.starts_with(&base))
}

pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub(crate) fn io_err(path: &Path, source: std::io::Error) -> EditError {
    EditError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Replace `path` with `bytes` through a hidden temp file in the same
/// folder, keeping the file's permissions.
fn atomic_replace(path: &Path, bytes: &[u8]) -> Result<(), EditError> {
    let name = path
        .file_name()
        .expect("vault paths have a file name")
        .to_string_lossy();
    // Hidden, and not `.md`: the vault scan and `monk watch` ignore it.
    let tmp = path.with_file_name(format!(".{name}.monk-tmp"));
    let written = (|| {
        fs::write(&tmp, bytes)?;
        fs::set_permissions(&tmp, fs::metadata(path)?.permissions())?;
        fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(io_err(path, e));
    }
    Ok(())
}

fn is_editable(rel: &str) -> bool {
    Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EDITABLE.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Move `from` to `to`, creating `to`'s folder. Returns `false`, moving
/// nothing, if `to` exists. A hard link makes the check and the move one
/// step where the file system has them; elsewhere it falls back to a
/// check, then a rename.
fn move_no_replace(from: &Path, to: &Path) -> Result<bool, EditError> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
    }
    // A change of case only, on a case-insensitive file system: `to` "exists"
    // because it is `from`.
    let same_file = is_same_file(from, to);
    if !same_file {
        match fs::hard_link(from, to) {
            Ok(()) => {
                fs::remove_file(from).map_err(|e| io_err(from, e))?;
                return Ok(true);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
            Err(_) if to.exists() => return Ok(false),
            Err(_) => {} // no hard links here (FAT, some network shares)
        }
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(true),
        // A project's trash is in the data folder, which can be on another
        // disk: copy, then remove the original.
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            let bytes = fs::read(from).map_err(|e| io_err(from, e))?;
            match create_new(to, &bytes) {
                Ok(()) => {}
                Err(EditError::Io { source, .. })
                    if source.kind() == std::io::ErrorKind::AlreadyExists =>
                {
                    return Ok(false);
                }
                Err(e) => return Err(e),
            }
            if let Ok(meta) = fs::metadata(from) {
                let _ = fs::set_permissions(to, meta.permissions());
            }
            fs::remove_file(from).map_err(|e| io_err(from, e))?;
            Ok(true)
        }
        Err(e) => Err(io_err(from, e)),
    }
}

#[cfg(unix)]
fn is_same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn is_same_file(_: &Path, _: &Path) -> bool {
    false // a case-only rename is refused as "exists"
}

/// Create `path` with `bytes`; fails with `AlreadyExists` if it is there.
fn create_new(path: &Path, bytes: &[u8]) -> Result<(), EditError> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
    }
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| io_err(path, e))?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| io_err(path, e))
}

/// A file name for a note title: characters that links or file systems
/// cannot hold are dropped.
pub fn file_stem_for(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let stem = words.join(" ");
    let stem = stem.trim_start_matches('.');
    if stem.is_empty() {
        "Untitled".to_owned()
    } else {
        stem.chars().take(120).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_only_an_unchanged_file() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let file = dir.path().join("A.md");
        fs::write(&file, "one\r\ntwo\r\n").unwrap();

        let patch = Patch::new("A.md", "one\r\ntwo\r\n", "one\r\nTWO\r\n".into());
        assert_eq!(patch.counts(), (1, 1));
        assert_eq!(
            patch.hunks[0].lines[1..],
            [
                DiffLine::Removed("two".into()),
                DiffLine::Added("TWO".into())
            ]
        );
        assert_eq!(vault.apply_patch(&patch).unwrap(), Applied::Written);
        assert_eq!(fs::read_to_string(&file).unwrap(), "one\r\nTWO\r\n");
        let left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|n| n != ".monk")
            .collect();
        assert_eq!(left, ["A.md"], "no temp file left behind");
        // The version it replaced is in the history.
        let snaps = vault.history().of("A.md").unwrap();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].reason, "patch");
        assert_eq!(
            vault.history().read(&snaps[0].hash).unwrap(),
            b"one\r\ntwo\r\n"
        );

        // Applying it again: the base no longer matches, nothing is written.
        fs::write(&file, "edited meanwhile").unwrap();
        assert!(matches!(
            vault.apply_patch(&patch).unwrap(),
            Applied::Skipped(_)
        ));
        assert_eq!(fs::read_to_string(&file).unwrap(), "edited meanwhile");
    }

    #[test]
    fn user_saves_are_hash_checked() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        // Create: only if absent.
        let Saved::Written { hash } = vault.write_text("N/New.md", None, "one").unwrap() else {
            panic!("created")
        };
        assert!(matches!(
            vault.write_text("N/New.md", None, "again").unwrap(),
            Saved::Conflict { current: Some(_) }
        ));
        // Update: only from the hash last read.
        assert!(matches!(
            vault.write_text("N/New.md", Some(&hash), "two").unwrap(),
            Saved::Written { .. }
        ));
        assert_eq!(
            vault.write_text("N/New.md", Some(&hash), "three").unwrap(),
            Saved::Conflict {
                current: Some(hash_bytes(b"two"))
            }
        );
        assert_eq!(vault.read_text("N/New.md").unwrap().0, "two");
        // What a save replaced can be had back.
        let snaps = vault.history().of("N/New.md").unwrap();
        assert_eq!(snaps.len(), 1);
        assert_eq!(
            (
                snaps[0].reason.as_str(),
                vault.history().read(&snaps[0].hash).unwrap()
            ),
            ("save", b"one".to_vec())
        );
        // A deleted file is a conflict, not a silent re-create.
        fs::remove_file(dir.path().join("N/New.md")).unwrap();
        assert_eq!(
            vault.write_text("N/New.md", Some(&hash), "x").unwrap(),
            Saved::Conflict { current: None }
        );
    }

    #[test]
    fn saves_keep_one_version_per_interval() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let save = |vault: &Vault, text: &str| {
            let base = vault.read_text("N.md").ok().map(|(_, h)| h);
            assert!(matches!(
                vault.write_text("N.md", base.as_deref(), text).unwrap(),
                Saved::Written { .. }
            ));
        };
        save(&vault, "v1");
        save(&vault, "v2"); // keeps v1: the first version of a session
        save(&vault, "v3"); // within the interval: v2 is not kept
        save(&vault, "v4");
        let kept: Vec<Vec<u8>> = vault
            .history()
            .of("N.md")
            .unwrap()
            .iter()
            .map(|s| vault.history().read(&s.hash).unwrap())
            .collect();
        assert_eq!(kept, [b"v1".to_vec()]);

        // A version another program wrote is always kept, interval or not.
        fs::write(dir.path().join("N.md"), "from elsewhere").unwrap();
        save(&vault, "v4b");
        assert_eq!(
            vault
                .history()
                .read(&vault.history().of("N.md").unwrap()[0].hash)
                .unwrap(),
            b"from elsewhere"
        );

        // With no interval every replaced version is kept.
        let vault = Vault::open(dir.path()).unwrap().with_save_interval(0);
        save(&vault, "v5");
        save(&vault, "v6");
        assert_eq!(vault.history().of("N.md").unwrap().len(), 4);
    }

    #[test]
    fn new_notes_get_free_names() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        assert_eq!(
            vault.create_note("Inbox", "A: b/c?", "x").unwrap(),
            "Inbox/A b c.md"
        );
        assert_eq!(
            vault.create_note("Inbox/", "A: b/c?", "y").unwrap(),
            "Inbox/A b c 1.md"
        );
        assert_eq!(vault.create_note("", "  ", "z").unwrap(), "Untitled.md");
        assert_eq!(
            fs::read_to_string(dir.path().join("Inbox/A b c.md")).unwrap(),
            "x"
        );
    }

    #[test]
    fn reads_stay_out_of_state_folders() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".monk")).unwrap();
        fs::write(dir.path().join(".monk/neo4j.env"), "secret").unwrap();
        fs::write(dir.path().join("doc.pdf"), "%PDF").unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        assert!(vault.read_bytes(".monk/neo4j.env").is_err());
        assert!(vault.read_bytes("../etc/passwd").is_err());
        assert_eq!(vault.read_bytes("doc.pdf").unwrap(), b"%PDF");
        assert!(vault.read_text("doc.pdf").is_err(), "not an editable type");
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_out_of_the_vault_are_refused() {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("x.md"), "outside").unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        assert!(vault.read_text("link/x.md").is_err());
        assert!(vault.write_text("link/new.md", None, "x").is_err());
    }

    #[test]
    fn refuses_paths_outside_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        for bad in [
            "../x.md",
            "/etc/passwd.md",
            "a/../../b.md",
            "notes.txt",
            ".monk/config.toml",
        ] {
            let patch = Patch::new(bad, "", "x".into());
            assert!(
                matches!(vault.apply_patch(&patch), Err(EditError::OutsideVault(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn puts_are_create_or_hash_checked_replace() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let put = |path: &str, base: Option<&str>, content: &[u8]| FileOp::Put {
            path: path.into(),
            base_hash: base.map(str::to_owned),
            content: content.to_vec(),
        };
        assert_eq!(
            vault.apply_op(&put("img/a.png", None, b"\x89PNG")).unwrap(),
            Applied::Written
        );
        assert!(matches!(
            vault.apply_op(&put("img/a.png", None, b"other")).unwrap(),
            Applied::Skipped(_)
        ));
        fs::write(dir.path().join("N.md"), "one").unwrap();
        assert!(matches!(
            vault
                .apply_op(&put("N.md", Some(&hash_bytes(b"stale")), b"two"))
                .unwrap(),
            Applied::Skipped(_)
        ));
        assert_eq!(
            vault
                .apply_op(&put("N.md", Some(&hash_bytes(b"one")), b"two"))
                .unwrap(),
            Applied::Written
        );
        assert_eq!(fs::read_to_string(dir.path().join("N.md")).unwrap(), "two");
        assert_eq!(vault.history().of("N.md").unwrap()[0].reason, "sync");
        // Synced settings yes; Monk's local state and git's never.
        assert!(vault.may_sync(".obsidian/app.json"));
        assert!(vault.may_sync(".monk/config.toml"));
        assert!(vault.may_sync(".monk/types/Book.toml"));
        for bad in [
            ".monk/history/log.jsonl",
            ".monk/graph/x",
            ".git/config",
            ".trash/a.md",
            "../x",
        ] {
            assert!(!vault.may_sync(bad), "{bad}");
            assert!(vault.apply_op(&put(bad, None, b"x")).is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let file = dir.path().join("P.md");
        fs::write(&file, "a").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        vault
            .apply_patch(&Patch::new("P.md", "a", "b".into()))
            .unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn code_files_read_and_save_like_notes() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.path().join("Makefile"), "all:\n").unwrap();
        fs::write(dir.path().join("blob.bin"), [0u8, 1, 2]).unwrap();
        fs::write(dir.path().join("bad.txt"), [0xffu8, 0xfe]).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let (text, hash) = vault.read_text("src/main.rs").unwrap();
        assert_eq!(text, "fn main() {}\n");
        assert!(vault.read_text("Makefile").is_ok());
        assert!(matches!(
            vault.read_text("blob.bin"),
            Err(EditError::OutsideVault(_))
        ));
        assert!(matches!(
            vault.read_text("bad.txt"),
            Err(EditError::Refused(_))
        ));
        // A save is hash-checked and keeps the old version.
        let saved = vault
            .write_text("src/main.rs", Some(&hash), "fn main() { run() }\n")
            .unwrap();
        assert!(matches!(saved, Saved::Written { .. }));
        assert!(matches!(
            vault.write_text("src/main.rs", Some(&hash), "x").unwrap(),
            Saved::Conflict { .. }
        ));
        assert_eq!(vault.history().of("src/main.rs").unwrap().len(), 1);
        assert!(matches!(
            vault.write_text(".git/config", None, "x"),
            Err(EditError::OutsideVault(_))
        ));
    }

    #[test]
    fn a_huge_text_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let big = vec![b'a'; (crate::MAX_TEXT_BYTES + 1) as usize];
        fs::write(dir.path().join("big.log"), big).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        assert!(matches!(
            vault.read_text("big.log"),
            Err(EditError::Refused(_))
        ));
    }
}
