//! Moving, trashing and restoring files. Planning only reads: the result is
//! a [`FileOp`] (plus link [`Patch`]es for a move) for the user to review,
//! and [`Vault::apply_op`] / [`Vault::apply_patch`] to write.
//!
//! Deleted files go to `.trash/` at the vault root, as in Obsidian, at the
//! same relative path (`Projects/Old.md` -> `.trash/Projects/Old.md`, then
//! `Old 1.md`, ... if taken). `.monk/trash.jsonl` remembers where each came
//! from and when; without it, `restore` puts a file back at its mirrored
//! path.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use monk_core::{MONK_DIR, Note, NoteId};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::edit::{EditError, FileOp, Patch, TRASH_DIR, hash_bytes, io_err};
use crate::fix::{FixSkip, Form, rewrite_links};
use crate::resolve::is_attachment;
use crate::{FileKind, Resolver, Target, Vault};

const TRASH_LOG: &str = "trash.jsonl";

/// Everything `monk mv` will do: the moves, then the link fixes.
#[derive(Debug)]
pub struct MovePlan {
    /// One move per file; a folder move lists every file in it.
    pub ops: Vec<FileOp>,
    /// Notes whose links would reach another file (or none) after the
    /// moves, rewritten to keep reaching the file they reach now. A patch
    /// to a moved note carries its new path: apply it after the moves.
    pub patches: Vec<Patch>,
    /// Files and notes not planned for; nothing is written to them.
    pub skipped: Vec<FixSkip>,
}
/// A file in `.trash/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrashEntry {
    /// Path inside `.trash/`, `/`-separated.
    pub trashed: String,
    /// Where it was before; the mirrored path when the log does not know.
    pub original: String,
    /// When it was trashed (seconds since the Unix epoch), if logged.
    pub at: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct LogLine {
    trashed: String,
    path: String,
    at: u64,
}

impl Vault {
    /// Plan moving note `from` to the vault-relative path `to` (ending in
    /// `.md`), keeping every link that reaches a note today reaching the
    /// same note afterwards. `notes` is a fresh scan.
    pub fn plan_move(
        &self,
        notes: &[Note],
        from: &NoteId,
        to: &str,
    ) -> Result<MovePlan, EditError> {
        let note = notes
            .iter()
            .find(|n| &n.id == from)
            .ok_or_else(|| EditError::Refused(format!("no note {from}")))?;
        let to = to.trim_start_matches('/');
        if self.vault_path(to, Some(&["md"])).is_err() {
            return Err(EditError::Refused(format!(
                "cannot move to {to}: give a .md path inside the vault"
            )));
        }
        self.plan_moves(notes, &[(note.path.clone(), to.to_owned())])
    }

    /// Plan moving the file or folder at vault path `from` to `to`. A
    /// folder moves with everything in it (to a path that does not exist
    /// yet); links to the notes and attachments in it are kept working.
    pub fn plan_path_move(
        &self,
        notes: &[Note],
        from: &str,
        to: &str,
    ) -> Result<MovePlan, EditError> {
        let from = from.trim_matches('/');
        let to = to.trim_matches('/');
        let refuse_from =
            || EditError::Refused(format!("{from} is not a file or folder in the vault"));
        let path = self.vault_path(from, None).map_err(|_| refuse_from())?;
        if path.is_file() {
            return self.plan_moves(notes, &[(from.to_owned(), to.to_owned())]);
        }
        if !path.is_dir() || path.is_symlink() {
            return Err(refuse_from());
        }
        if to == from {
            return Err(EditError::Refused(format!("{from} is already at {to}")));
        }
        let lower = to.to_lowercase();
        if lower.starts_with(&format!("{}/", from.to_lowercase())) {
            return Err(EditError::Refused(format!(
                "cannot move {from} into itself"
            )));
        }
        let dest = self.vault_path(to, None).map_err(|_| {
            EditError::Refused(format!("cannot move to {to}: give a path inside the vault"))
        })?;
        if dest.exists() && !lower.eq_ignore_ascii_case(from) {
            return Err(EditError::Refused(format!(
                "{to} already exists; give a new folder path"
            )));
        }

        let mut moves = Vec::new();
        let mut skipped = Vec::new();
        let walker = WalkDir::new(&path)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !(e.file_type().is_dir()
                        && e.file_name()
                            .to_str()
                            .is_some_and(|n| crate::SKIP_DIRS.contains(&n)))
            });
        for entry in walker {
            let entry = entry.map_err(|e| EditError::Io {
                path: path.clone(),
                source: e.into(),
            })?;
            let inner = entry
                .path()
                .strip_prefix(&path)
                .expect("walkdir yields paths under the root")
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            if entry.file_type().is_file() {
                moves.push((format!("{from}/{inner}"), format!("{to}/{inner}")));
            } else if entry.file_type().is_symlink() {
                skipped.push(FixSkip {
                    path: format!("{from}/{inner}"),
                    reason: "a symbolic link; not moved".into(),
                });
            }
        }
        if moves.is_empty() {
            return Err(EditError::Refused(format!("{from} has no files to move")));
        }
        let mut plan = self.plan_moves(notes, &moves)?;
        plan.skipped.splice(0..0, skipped);
        Ok(plan)
    }

    /// Plan moving files (notes and attachments, vault paths) at once,
    /// keeping every link that reaches a file today reaching the same file
    /// afterwards. A note keeps its `.md` extension; nothing moves onto an
    /// existing file. `notes` is a fresh scan.
    pub fn plan_moves(
        &self,
        notes: &[Note],
        moves: &[(String, String)],
    ) -> Result<MovePlan, EditError> {
        let by_path: HashMap<&str, &Note> = notes.iter().map(|n| (n.path.as_str(), n)).collect();
        let mut ops = Vec::with_capacity(moves.len());
        let mut moved_notes: HashMap<NoteId, (NoteId, String)> = HashMap::new();
        let mut moved_files: HashMap<String, String> = HashMap::new();
        let mut texts: HashMap<NoteId, (String, String)> = HashMap::new();
        let mut dests: HashSet<String> = HashSet::new();
        for (from, to) in moves {
            let from = from.trim_start_matches('/');
            let to = to.trim_start_matches('/');
            let from_path = self
                .vault_path(from, None)
                .ok()
                .filter(|p| p.is_file())
                .ok_or_else(|| EditError::Refused(format!("{from} is not a file in the vault")))?;
            let to_path = self.vault_path(to, None).map_err(|_| {
                EditError::Refused(format!("cannot move to {to}: give a path inside the vault"))
            })?;
            let note = is_md(from);
            if note != is_md(to) {
                return Err(EditError::Refused(if note {
                    format!("cannot move {from} to {to}: a note keeps its .md extension")
                } else {
                    format!("cannot move {from} to {to}: only notes end in .md")
                }));
            }
            if to == from {
                return Err(EditError::Refused(format!("{from} is already at {to}")));
            }
            if to.contains(['#', '^', '[', ']', '|']) {
                return Err(EditError::Refused(format!(
                    "cannot move to {to}: links cannot reach a name with # ^ [ ] or |"
                )));
            }
            let case_only = to.eq_ignore_ascii_case(from);
            if (to_path.exists() || to_path.is_symlink()) && !case_only {
                return Err(EditError::Refused(format!("{to} already exists")));
            }
            if !dests.insert(to.to_lowercase()) {
                return Err(EditError::Refused(format!("two files would move to {to}")));
            }
            let base_hash = if note {
                let n = by_path.get(from).ok_or_else(|| {
                    EditError::Refused(format!("{from} is not in the scan; run the command again"))
                })?;
                let (text, hash) = self.read_note(n)?;
                if hash != n.hash {
                    return Err(EditError::Refused(format!(
                        "{from} changed since it was scanned; run the command again"
                    )));
                }
                let new_id = NoteId::from_rel_path(Path::new(to));
                moved_notes.insert(n.id.clone(), (new_id, to.to_owned()));
                texts.insert(n.id.clone(), (text, hash.clone()));
                hash
            } else {
                let bytes = fs::read(&from_path).map_err(|e| io_err(&from_path, e))?;
                moved_files.insert(from.to_owned(), to.to_owned());
                hash_bytes(&bytes)
            };
            ops.push(FileOp::Move {
                from: from.to_owned(),
                to: to.to_owned(),
                base_hash,
            });
        }

        let mut after_notes = notes.to_vec();
        for n in &mut after_notes {
            if let Some((id, path)) = moved_notes.get(&n.id) {
                n.id = id.clone();
                n.path = path.clone();
            }
        }
        let before = Resolver::new(notes);
        let after = Resolver::new(&after_notes);
        let renamed = |id: NoteId| moved_notes.get(&id).map_or(id, |(new, _)| new.clone());
        // The note a link should keep reaching, if the moves change where
        // it goes.
        let retarget_note = |target: &str| -> Option<NoteId> {
            let Target::Note(now) = before.resolve(target) else {
                return None;
            };
            let want = renamed(now);
            match after.resolve(target) {
                Target::Note(then) if then == want => None,
                _ => Some(want),
            }
        };
        let short_note = |id: &NoteId| -> String {
            match after.resolve(id.basename()) {
                Target::Note(found) if &found == id => id.basename().to_owned(),
                _ => id.as_str().to_owned(),
            }
        };

        // Attachments resolve the same way, by path or trailing path.
        let attachments: Vec<String> = if moved_files.is_empty() {
            Vec::new()
        } else {
            self.files()
                .map_err(|e| EditError::Refused(format!("cannot list the vault: {e}")))?
                .into_iter()
                .filter(|f| !matches!(f.kind, FileKind::Folder | FileKind::Note))
                .map(|f| f.path)
                .collect()
        };
        let files_before = FileIndex::new(attachments.iter().cloned());
        let files_after = FileIndex::new(
            attachments
                .iter()
                .map(|p| moved_files.get(p).cloned().unwrap_or_else(|| p.clone())),
        );
        let retarget_file = |target: &str| -> Option<String> {
            let now = files_before.resolve(target)?;
            let want = moved_files.get(now).map_or(now, String::as_str);
            match files_after.resolve(target) {
                Some(then) if then == want => None,
                _ => Some(want.to_owned()),
            }
        };
        let short_file = |path: &str| -> String {
            let name = path.rsplit('/').next().unwrap_or(path);
            match files_after.resolve(name) {
                Some(found) if found == path => name.to_owned(),
                _ => path.to_owned(),
            }
        };
        let retarget = |target: &str, form: Form| -> Option<String> {
            match form {
                Form::Wiki if is_attachment(target) => {
                    retarget_file(target).map(|p| short_file(&p))
                }
                Form::Wiki => retarget_note(target).map(|id| short_note(&id)),
                Form::Markdown => retarget_note(target).map(|id| format!("{}.md", id.as_str())),
                Form::Asset => retarget_file(target),
            }
        };

        let mut plan = MovePlan {
            ops,
            patches: Vec::new(),
            skipped: Vec::new(),
        };
        for n in notes {
            // Markdown links to attachments (`![](a.png)`) are not in
            // `links`: with attachments moving, every note is read.
            let by_links = n
                .links
                .iter()
                .any(|l| retarget(&l.target, Form::Wiki).is_some());
            if !by_links && moved_files.is_empty() {
                continue;
            }
            let (text, hash) = match texts.remove(&n.id) {
                Some(read) => read,
                None => self.read_note(n)?,
            };
            let new_text = rewrite_links(&text, |target, form| retarget(target, form));
            if new_text == text {
                continue;
            }
            if hash != n.hash {
                plan.skipped.push(FixSkip {
                    path: n.path.clone(),
                    reason: "changed since it was scanned; run the command again".into(),
                });
                continue;
            }
            let path = moved_notes.get(&n.id).map_or(n.path.as_str(), |(_, p)| p);
            plan.patches.push(Patch::new(path, &text, new_text));
        }
        Ok(plan)
    }

    /// Plan moving a file (note or attachment) into `.trash/`.
    pub fn plan_trash(&self, rel: &str) -> Result<FileOp, EditError> {
        let rel = rel.trim_start_matches('/');
        let path = self.synced_path(rel)?;
        if !path.is_file() {
            return Err(EditError::Refused(format!(
                "{rel} is not a file in the vault"
            )));
        }
        let bytes = fs::read(&path).map_err(|e| io_err(&path, e))?;
        let trashed = free_name(rel, |cand| {
            self.trash_path(cand)
                .map(|p| !p.exists() && !p.is_symlink())
        })?;
        Ok(FileOp::Trash {
            path: rel.to_owned(),
            trashed,
            base_hash: hash_bytes(&bytes),
        })
    }

    /// Plan putting `.trash/<trashed>` back, at `to` or where it came from.
    pub fn plan_restore(&self, trashed: &str, to: Option<&str>) -> Result<FileOp, EditError> {
        let trashed = trashed
            .trim_start_matches('/')
            .trim_start_matches(&format!("{TRASH_DIR}/"));
        let path = self.trash_path(trashed)?;
        if !path.is_file() {
            return Err(EditError::Refused(format!(
                "{TRASH_DIR}/{trashed} is not in the trash; `monk trash list` shows what is"
            )));
        }
        let to = match to {
            Some(to) => to.trim_start_matches('/').to_owned(),
            None => self
                .trash()?
                .into_iter()
                .find(|e| e.trashed == trashed)
                .map_or_else(|| trashed.to_owned(), |e| e.original),
        };
        if self.synced_path(&to)?.exists() {
            return Err(EditError::Refused(format!(
                "{to} exists; restore to another path with --to"
            )));
        }
        let bytes = fs::read(&path).map_err(|e| io_err(&path, e))?;
        Ok(FileOp::Restore {
            trashed: trashed.to_owned(),
            to,
            base_hash: hash_bytes(&bytes),
        })
    }

    /// Every file in `.trash/`, most recently trashed first.
    pub fn trash(&self) -> Result<Vec<TrashEntry>, EditError> {
        let dir = self.root().join(TRASH_DIR);
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let log = read_log(self)?;
        let mut out = Vec::new();
        for entry in WalkDir::new(&dir).follow_links(false) {
            let entry = entry.map_err(|e| EditError::Io {
                path: dir.clone(),
                source: e.into(),
            })?;
            if !entry.file_type().is_file() {
                continue;
            }
            let trashed = entry
                .path()
                .strip_prefix(&dir)
                .expect("walkdir yields paths under the root")
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let logged = log.get(&trashed);
            out.push(TrashEntry {
                original: logged.map_or_else(|| trashed.clone(), |l| l.path.clone()),
                at: logged.map(|l| l.at),
                trashed,
            });
        }
        out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.trashed.cmp(&b.trashed)));
        Ok(out)
    }

    /// A note's current text and its hash.
    fn read_note(&self, note: &Note) -> Result<(String, String), EditError> {
        let path = self.note_path(&note.path)?;
        let text = fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
        let hash = hash_bytes(text.as_bytes());
        Ok((text, hash))
    }
}

fn is_md(rel: &str) -> bool {
    Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

/// Attachment paths, for resolving `![[image.png]]` and `![](img/a.png)`:
/// the exact path, else the shortest path ending with the target at a
/// folder boundary; case is ignored.
struct FileIndex {
    by_path: HashMap<String, String>,
    by_suffix: HashMap<String, Vec<String>>,
}

impl FileIndex {
    fn new(paths: impl Iterator<Item = String>) -> Self {
        let mut index = FileIndex {
            by_path: HashMap::new(),
            by_suffix: HashMap::new(),
        };
        for path in paths {
            let key = path.to_lowercase();
            for (i, _) in key.match_indices('/') {
                index
                    .by_suffix
                    .entry(key[i + 1..].to_owned())
                    .or_default()
                    .push(path.clone());
            }
            index.by_path.insert(key, path);
        }
        for paths in index.by_suffix.values_mut() {
            paths.sort_by_key(|p| (p.len(), p.clone()));
        }
        index
    }

    fn resolve(&self, target: &str) -> Option<&str> {
        let key = target.trim().trim_start_matches('/').to_lowercase();
        self.by_path
            .get(&key)
            .or_else(|| self.by_suffix.get(&key).and_then(|p| p.first()))
            .map(String::as_str)
    }
}

/// `rel`, or `rel` with ` 1`, ` 2`, ... before the extension, whichever
/// `free` accepts first.
fn free_name(
    rel: &str,
    free: impl Fn(&str) -> Result<bool, EditError>,
) -> Result<String, EditError> {
    let (dir, name) = rel.rsplit_once('/').map_or(("", rel), |(d, n)| (d, n));
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    for n in 0..1000 {
        let name = match n {
            0 => format!("{stem}{ext}"),
            n => format!("{stem} {n}{ext}"),
        };
        let cand = if dir.is_empty() {
            name
        } else {
            format!("{dir}/{name}")
        };
        if free(&cand)? {
            return Ok(cand);
        }
    }
    Err(EditError::Refused(format!("no free name for {rel}")))
}

/// Record that `path` went to `.trash/<trashed>`.
pub(crate) fn log_trashed(vault: &Vault, path: &str, trashed: &str) -> std::io::Result<()> {
    let dir = vault.root().join(MONK_DIR);
    fs::create_dir_all(&dir)?;
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let line = serde_json::to_string(&LogLine {
        trashed: trashed.to_owned(),
        path: path.to_owned(),
        at,
    })?;
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(TRASH_LOG))?;
    writeln!(f, "{line}")
}

/// The latest log line for each trashed path. Unreadable lines are skipped:
/// the log is a convenience, the files in `.trash/` are what count.
fn read_log(vault: &Vault) -> Result<HashMap<String, LogLine>, EditError> {
    let path = vault.root().join(MONK_DIR).join(TRASH_LOG);
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(e) => return Err(io_err(&path, e)),
    };
    Ok(text
        .lines()
        .filter_map(|l| serde_json::from_str::<LogLine>(l).ok())
        .map(|l| (l.trashed.clone(), l))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Applied, parse_note};

    fn vault_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let p = dir.path().join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    fn read(dir: &tempfile::TempDir, path: &str) -> String {
        fs::read_to_string(dir.path().join(path)).unwrap()
    }

    #[test]
    fn move_rewrites_links_that_would_break() {
        let (dir, vault) = vault_with(&[
            (
                "Projects/Monk.md",
                "# Monk\nsee [[Ideas]] and [[Projects/Monk#Plan]]\n",
            ),
            ("Ideas.md", "x"),
            (
                "Index.md",
                "[[Projects/Monk]] [[Monk|the plan]] [m](Projects/Monk.md) `[[Projects/Monk]]`\n",
            ),
            ("Other.md", "[[Ideas]]"),
        ]);
        let notes = vault.scan().unwrap().notes;
        let plan = vault
            .plan_move(&notes, &"Projects/Monk".into(), "Archive/Monk.md")
            .unwrap();
        assert!(plan.skipped.is_empty());
        let by_path: HashMap<_, _> = plan
            .patches
            .iter()
            .map(|p| (p.path.as_str(), p.new_text.as_str()))
            .collect();
        assert_eq!(by_path.len(), 2, "{by_path:?}");
        assert_eq!(
            by_path["Index.md"],
            "[[Monk]] [[Monk|the plan]] [m](Archive/Monk.md) `[[Projects/Monk]]`\n"
        );
        // The moved note's own self-link; its patch names the new path.
        assert_eq!(
            by_path["Archive/Monk.md"],
            "# Monk\nsee [[Ideas]] and [[Monk#Plan]]\n"
        );

        assert_eq!(plan.ops.len(), 1);
        assert_eq!(vault.apply_op(&plan.ops[0]).unwrap(), Applied::Written);
        for p in &plan.patches {
            assert_eq!(vault.apply_patch(p).unwrap(), Applied::Written);
        }
        assert!(!dir.path().join("Projects/Monk.md").exists());
        assert!(dir.path().join("Projects").is_dir(), "folders are kept");
        assert_eq!(read(&dir, "Archive/Monk.md"), by_path["Archive/Monk.md"]);

        // Every link that reached a note still does.
        let notes = vault.scan().unwrap().notes;
        let r = Resolver::new(&notes);
        let missing: Vec<_> = r
            .resolve_all(&notes)
            .into_iter()
            .filter(|l| matches!(l.target, Target::Missing(_)))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn move_keeps_links_to_other_notes_unambiguous() {
        // Moving `A/Draft` to `Plan` would steal `[[Plan]]` from `B/Plan`
        // (shorter ids win); that link is pinned to its full id.
        let (dir, vault) = vault_with(&[
            ("A/Draft.md", "draft"),
            ("B/Plan.md", "plan"),
            ("Index.md", "[[Plan]] [[Draft]]\n"),
        ]);
        let notes = vault.scan().unwrap().notes;
        let plan = vault
            .plan_move(&notes, &"A/Draft".into(), "Plan.md")
            .unwrap();
        assert_eq!(plan.patches.len(), 1);
        assert_eq!(plan.patches[0].new_text, "[[B/Plan]] [[Plan]]\n");
        vault.apply_op(&plan.ops[0]).unwrap();
        vault.apply_patch(&plan.patches[0]).unwrap();
        let index = parse_note(Path::new("Index.md"), &read(&dir, "Index.md"));
        let notes = vault.scan().unwrap().notes;
        let r = Resolver::new(&notes);
        let targets: Vec<_> = index.links.iter().map(|l| r.resolve(&l.target)).collect();
        assert_eq!(
            targets,
            [Target::Note("B/Plan".into()), Target::Note("Plan".into())]
        );
    }

    #[test]
    fn move_refusals_and_links_to_paths_with_spaces() {
        let (_dir, vault) =
            vault_with(&[("A.md", "a"), ("B.md", "b"), ("Index.md", "[a](A.md)\n")]);
        let notes = vault.scan().unwrap().notes;
        for (to, why) in [
            ("B.md", "already exists"),
            ("A.md", "already at"),
            ("A.txt", ".md path"),
            ("../A.md", ".md path"),
        ] {
            let err = vault.plan_move(&notes, &"A".into(), to).unwrap_err();
            assert!(err.to_string().contains(why), "{to}: {err}");
        }
        let plan = vault.plan_move(&notes, &"A".into(), "New A.md").unwrap();
        assert_eq!(plan.patches.len(), 1);
        assert_eq!(plan.patches[0].path, "Index.md");
        assert_eq!(plan.patches[0].new_text, "[a](New%20A.md)\n");
    }

    #[test]
    fn a_move_is_skipped_if_the_note_changed_or_the_target_appeared() {
        let (dir, vault) = vault_with(&[("A.md", "a")]);
        let notes = vault.scan().unwrap().notes;
        let plan = vault.plan_move(&notes, &"A".into(), "B.md").unwrap();
        fs::write(dir.path().join("B.md"), "someone else").unwrap();
        assert!(matches!(
            vault.apply_op(&plan.ops[0]).unwrap(),
            Applied::Skipped(_)
        ));
        assert_eq!(read(&dir, "B.md"), "someone else");
        fs::remove_file(dir.path().join("B.md")).unwrap();
        fs::write(dir.path().join("A.md"), "edited").unwrap();
        assert!(matches!(
            vault.apply_op(&plan.ops[0]).unwrap(),
            Applied::Skipped(_)
        ));
        assert_eq!(read(&dir, "A.md"), "edited");
    }

    /// Apply a plan, then check that no link in the vault is broken.
    fn apply_and_check(vault: &Vault, plan: &MovePlan) {
        for op in &plan.ops {
            assert_eq!(vault.apply_op(op).unwrap(), Applied::Written, "{op:?}");
        }
        for p in &plan.patches {
            assert_eq!(
                vault.apply_patch(p).unwrap(),
                Applied::Written,
                "{}",
                p.path
            );
        }
        let notes = vault.scan().unwrap().notes;
        let r = Resolver::new(&notes);
        let missing: Vec<_> = r
            .resolve_all(&notes)
            .into_iter()
            .filter(|l| matches!(l.target, Target::Missing(_)))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn moving_an_attachment_keeps_embeds_and_links_working() {
        let (dir, vault) = vault_with(&[
            ("img/cat.png", "png"),
            ("other/dog.png", "png"),
            (
                "Note.md",
                "![[cat.png]] ![[img/cat.png|200]] ![](img/cat.png) [c](<img/cat.png>) ![[dog.png]]\n",
            ),
            ("Clean.md", "[[Note]]"),
        ]);
        let notes = vault.scan().unwrap().notes;
        let plan = vault
            .plan_path_move(&notes, "img/cat.png", "Assets/cat 2.png")
            .unwrap();
        assert_eq!(plan.ops.len(), 1);
        assert_eq!(plan.patches.len(), 1);
        assert_eq!(
            plan.patches[0].new_text,
            "![[cat 2.png]] ![[cat 2.png|200]] ![](Assets/cat%202.png) [c](<Assets/cat 2.png>) ![[dog.png]]\n"
        );
        apply_and_check(&vault, &plan);
        assert_eq!(read(&dir, "Assets/cat 2.png"), "png");

        // A second file with the same name: the moved one is pinned to its
        // path, and the existing `[[dog.png]]` keeps the dog it had.
        let notes = vault.scan().unwrap().notes;
        let plan = vault
            .plan_path_move(&notes, "Assets/cat 2.png", "dog.png")
            .unwrap();
        assert_eq!(
            plan.patches[0].new_text,
            "![[dog.png]] ![[dog.png|200]] ![](dog.png) [c](<dog.png>) ![[other/dog.png]]\n"
        );
    }

    #[test]
    fn moving_a_folder_moves_everything_in_it() {
        let (dir, vault) = vault_with(&[
            (
                "Projects/Monk.md",
                "# Monk\n![[diagram.png]] [[Projects/Sub/Deep]]\n",
            ),
            ("Projects/Sub/Deep.md", "[[Monk]] ![](../x.png)"),
            ("Projects/diagram.png", "png"),
            ("Projects/.hidden", "h"),
            ("Monk.md", "root monk"),
            (
                "Index.md",
                "[[Projects/Monk]] [d](Projects/Sub/Deep.md) ![](Projects/diagram.png)\n",
            ),
        ]);
        let notes = vault.scan().unwrap().notes;
        for (from, to, why) in [
            ("Projects", "Projects/Inner", "into itself"),
            ("Projects", "Index.md", "already exists"),
            ("Nope", "X", "not a file or folder"),
            (".monk", "X", "not a file or folder"),
            ("Projects", "../X", "inside the vault"),
        ] {
            let err = vault.plan_path_move(&notes, from, to).unwrap_err();
            assert!(err.to_string().contains(why), "{from} -> {to}: {err}");
        }
        let plan = vault
            .plan_path_move(&notes, "Projects/", "Archive/2026 Projects")
            .unwrap();
        assert_eq!(plan.ops.len(), 4, "hidden files move too");
        assert!(plan.skipped.is_empty());
        let by_path: HashMap<_, _> = plan
            .patches
            .iter()
            .map(|p| (p.path.as_str(), p.new_text.as_str()))
            .collect();
        assert_eq!(
            by_path["Index.md"],
            "[[Archive/2026 Projects/Monk]] [d](Archive/2026%20Projects/Sub/Deep.md) ![](Archive/2026%20Projects/diagram.png)\n"
        );
        assert_eq!(
            by_path["Archive/2026 Projects/Monk.md"],
            "# Monk\n![[diagram.png]] [[Deep]]\n"
        );
        // `[[Monk]]` from inside meant the root note all along.
        assert!(!by_path.contains_key("Archive/2026 Projects/Sub/Deep.md"));
        apply_and_check(&vault, &plan);
        assert!(dir.path().join("Archive/2026 Projects/.hidden").is_file());
        assert_eq!(
            vault.remove_empty_folders("Projects").unwrap(),
            ["Projects/Sub", "Projects"]
        );
        assert!(!dir.path().join("Projects").exists());
    }

    #[test]
    fn batch_moves_refuse_conflicts() {
        let (_dir, vault) = vault_with(&[("A.md", "a"), ("b.png", "b"), ("c.png", "c")]);
        let notes = vault.scan().unwrap().notes;
        let moves = |pairs: &[(&str, &str)]| {
            let pairs: Vec<_> = pairs
                .iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect();
            vault.plan_moves(&notes, &pairs).unwrap_err().to_string()
        };
        assert!(moves(&[("A.md", "A.txt")]).contains("keeps its .md"));
        assert!(moves(&[("b.png", "b.md")]).contains("only notes"));
        assert!(moves(&[("b.png", "x.png"), ("c.png", "X.png")]).contains("two files"));
        assert!(moves(&[("b.png", "c.png")]).contains("already exists"));
        assert!(moves(&[("nope.png", "x.png")]).contains("not a file"));
        assert!(moves(&[("A.md", "C# notes.md")]).contains("links cannot reach"));
        assert!(moves(&[("b.png", "x[1].png")]).contains("links cannot reach"));
    }

    #[test]
    fn trash_and_restore() {
        let (dir, vault) = vault_with(&[("Projects/Old.md", "one"), ("Attachments/x.png", "png")]);
        assert!(vault.trash().unwrap().is_empty());
        let op = vault.plan_trash("Projects/Old.md").unwrap();
        assert_eq!(vault.apply_op(&op).unwrap(), Applied::Written);
        assert_eq!(read(&dir, ".trash/Projects/Old.md"), "one");
        assert!(!dir.path().join("Projects/Old.md").exists());

        // A second file with the same path gets a free name.
        fs::write(dir.path().join("Projects/Old.md"), "two").unwrap();
        let op = vault.plan_trash("Projects/Old.md").unwrap();
        let FileOp::Trash { trashed, .. } = &op else {
            panic!("{op:?}")
        };
        assert_eq!(trashed, "Projects/Old 1.md");
        vault.apply_op(&op).unwrap();
        vault
            .apply_op(&vault.plan_trash("Attachments/x.png").unwrap())
            .unwrap();

        let list = vault.trash().unwrap();
        assert_eq!(list.len(), 3);
        let old1 = list
            .iter()
            .find(|e| e.trashed == "Projects/Old 1.md")
            .unwrap();
        assert_eq!(old1.original, "Projects/Old.md");
        assert!(old1.at.is_some());

        // Restore goes back to where it came from, never over a file.
        let op = vault
            .plan_restore(".trash/Projects/Old 1.md", None)
            .unwrap();
        assert_eq!(vault.apply_op(&op).unwrap(), Applied::Written);
        assert_eq!(read(&dir, "Projects/Old.md"), "two");
        let err = vault.plan_restore("Projects/Old.md", None).unwrap_err();
        assert!(err.to_string().contains("--to"), "{err}");
        let op = vault
            .plan_restore("Projects/Old.md", Some("Projects/Old again.md"))
            .unwrap();
        vault.apply_op(&op).unwrap();
        assert_eq!(read(&dir, "Projects/Old again.md"), "one");

        // Without a log, the mirrored path is the original.
        fs::remove_file(dir.path().join(".monk/trash.jsonl")).unwrap();
        let list = vault.trash().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].original, "Attachments/x.png");
        assert_eq!(list[0].at, None);
    }

    #[test]
    fn trash_paths_stay_inside() {
        let (_dir, vault) = vault_with(&[("A.md", "a")]);
        assert!(vault.plan_trash("../A.md").is_err());
        assert!(vault.plan_trash(".monk/config.toml").is_err());
        assert!(vault.plan_trash("Nope.md").is_err());
        assert!(vault.plan_restore("../../etc/passwd", None).is_err());
        vault.apply_op(&vault.plan_trash("A.md").unwrap()).unwrap();
        assert!(vault.plan_restore("A.md", Some("../A.md")).is_err());
        assert!(vault.plan_restore("A.md", Some(".git/A.md")).is_err());
        assert!(vault.plan_restore("A.md", None).is_ok());
    }
}
