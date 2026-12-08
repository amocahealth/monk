//! Moving, trashing and restoring files. Planning only reads: the result is
//! a [`FileOp`] (plus link [`Patch`]es for a move) for the user to review,
//! and [`Vault::apply_op`] / [`Vault::apply_patch`] to write.
//!
//! Deleted files go to `.trash/` at the vault root, as in Obsidian, at the
//! same relative path (`Projects/Old.md` -> `.trash/Projects/Old.md`, then
//! `Old 1.md`, ... if taken). `.monk/trash.jsonl` remembers where each came
//! from and when; without it, `restore` puts a file back at its mirrored
//! path.

use std::collections::HashMap;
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
use crate::{Resolver, Target, Vault};

const TRASH_LOG: &str = "trash.jsonl";

/// Everything `monk mv` will do: the move, then the link fixes.
#[derive(Debug)]
pub struct MovePlan {
    pub op: FileOp,
    /// Notes whose links would reach another note (or none) after the move,
    /// rewritten to keep reaching the note they reach now. A patch to the
    /// moved note itself carries its new path: apply it after the move.
    pub patches: Vec<Patch>,
    /// Notes not planned for (changed since the scan); nothing is written.
    pub skipped: Vec<FixSkip>,
    /// Links that will break and cannot be rewritten (a Markdown link to a
    /// path with a space); the user has to fix them by hand.
    pub unfixable: Vec<FixSkip>,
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
        let to_path = self.vault_path(to, Some(&["md"])).map_err(|_| {
            EditError::Refused(format!(
                "cannot move to {to}: give a .md path inside the vault"
            ))
        })?;
        let new_id = NoteId::from_rel_path(Path::new(to));
        if new_id == note.id {
            return Err(EditError::Refused(format!("{from} is already at {to}")));
        }
        let case_only = new_id.as_str().eq_ignore_ascii_case(note.id.as_str());
        if to_path.exists() && !case_only {
            return Err(EditError::Refused(format!("{to} already exists")));
        }
        let (text, hash) = self.read_note(note)?;
        if hash != note.hash {
            return Err(EditError::Refused(format!(
                "{} changed since it was scanned; run the command again",
                note.path
            )));
        }

        let mut after_notes = notes.to_vec();
        for n in &mut after_notes {
            if n.id == note.id {
                n.id = new_id.clone();
                n.path = to.to_owned();
            }
        }
        let before = Resolver::new(notes);
        let after = Resolver::new(&after_notes);
        let renamed = |id: NoteId| if id == note.id { new_id.clone() } else { id };
        // The note a link should keep reaching, if the move changes where it
        // goes.
        let retarget = |target: &str| -> Option<NoteId> {
            if is_attachment(target) {
                return None;
            }
            let Target::Note(now) = before.resolve(target) else {
                return None;
            };
            let want = renamed(now);
            match after.resolve(target) {
                Target::Note(then) if then == want => None,
                _ => Some(want),
            }
        };
        let short = |id: &NoteId| -> String {
            match after.resolve(id.basename()) {
                Target::Note(found) if &found == id => id.basename().to_owned(),
                _ => id.as_str().to_owned(),
            }
        };

        let mut plan = MovePlan {
            op: FileOp::Move {
                from: note.path.clone(),
                to: to.to_owned(),
                base_hash: hash,
            },
            patches: Vec::new(),
            skipped: Vec::new(),
            unfixable: Vec::new(),
        };
        for n in notes {
            if !n.links.iter().any(|l| retarget(&l.target).is_some()) {
                continue;
            }
            let (text, hash) = if n.id == note.id {
                (text.clone(), n.hash.clone())
            } else {
                self.read_note(n)?
            };
            if hash != n.hash {
                plan.skipped.push(FixSkip {
                    path: n.path.clone(),
                    reason: "changed since it was scanned; run the command again".into(),
                });
                continue;
            }
            let mut broken = Vec::new();
            let new_text = rewrite_links(&text, |target, form| {
                let id = retarget(target)?;
                match form {
                    Form::Wiki => Some(short(&id)),
                    Form::Markdown if id.as_str().contains(char::is_whitespace) => {
                        broken.push(target.to_owned());
                        None
                    }
                    Form::Markdown => Some(format!("{}.md", id.as_str())),
                }
            });
            let path = if n.id == note.id { to } else { &n.path };
            for target in broken {
                plan.unfixable.push(FixSkip {
                    path: path.to_owned(),
                    reason: format!(
                        "the Markdown link to {target:?} cannot name a path with a space; fix it by hand"
                    ),
                });
            }
            if new_text != text {
                plan.patches.push(Patch::new(path, &text, new_text));
            }
        }
        Ok(plan)
    }

    /// Plan moving a file (note or attachment) into `.trash/`.
    pub fn plan_trash(&self, rel: &str) -> Result<FileOp, EditError> {
        let rel = rel.trim_start_matches('/');
        let path = self.vault_path(rel, None)?;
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
        if self.vault_path(&to, None)?.exists() {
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
        assert!(plan.skipped.is_empty() && plan.unfixable.is_empty());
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

        assert_eq!(vault.apply_op(&plan.op).unwrap(), Applied::Written);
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
        vault.apply_op(&plan.op).unwrap();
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
    fn move_refusals_and_unfixable_links() {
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
        assert!(plan.patches.is_empty());
        assert_eq!(plan.unfixable.len(), 1);
        assert_eq!(plan.unfixable[0].path, "Index.md");
    }

    #[test]
    fn a_move_is_skipped_if_the_note_changed_or_the_target_appeared() {
        let (dir, vault) = vault_with(&[("A.md", "a")]);
        let notes = vault.scan().unwrap().notes;
        let plan = vault.plan_move(&notes, &"A".into(), "B.md").unwrap();
        fs::write(dir.path().join("B.md"), "someone else").unwrap();
        assert!(matches!(
            vault.apply_op(&plan.op).unwrap(),
            Applied::Skipped(_)
        ));
        assert_eq!(read(&dir, "B.md"), "someone else");
        fs::remove_file(dir.path().join("B.md")).unwrap();
        fs::write(dir.path().join("A.md"), "edited").unwrap();
        assert!(matches!(
            vault.apply_op(&plan.op).unwrap(),
            Applied::Skipped(_)
        ));
        assert_eq!(read(&dir, "A.md"), "edited");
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
