//! Conflict copies that sync tools leave next to a file both sides changed
//! (docs/adr/0010), and their resolution as reviewed changes.
//!
//! Recognized names:
//! - Syncthing: `Note.sync-conflict-20261208-153000-ABCDEFG.md`
//! - Dropbox, Nextcloud, ownCloud, Obsidian and Monk's own git pull:
//!   `Note (… conflicted copy …).md`

use std::fs;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::edit::{EditError, FileOp, Patch, hash_bytes, io_err};
use crate::{FileKind, Vault, VaultError};

static SYNCTHING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<stem>.+?)\.sync-conflict-\d{8}-\d{6}(?:-[A-Za-z0-9]+)?(?P<ext>\.[^./]+)?$")
        .expect("valid regex")
});
static CONFLICTED_COPY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?P<stem>.+?) \((?:[^()]*\s)?conflicted copy(?:\s[^()]*)?\)(?P<ext>\.[^./]+)?$",
    )
    .expect("valid regex")
});

/// Lines in one file times lines in the other above which [`union_merge`]
/// gives up rather than spend seconds on one file.
const MERGE_CELLS: usize = 4_000_000;

/// A conflict copy and the file it is a copy of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConflictCopy {
    /// The copy, vault-relative.
    pub copy: String,
    /// The file it conflicts with, vault-relative.
    pub original: String,
    /// Whether the original still exists.
    pub original_exists: bool,
    /// Which tool's naming it follows: `syncthing` or `conflicted copy`.
    pub source: &'static str,
}

/// Which side a resolution keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// The original; the copy goes to the trash.
    Original,
    /// The copy's content, at the original's path; the copy goes to the trash.
    Copy,
    /// Both: the lines of the copy that the original lacks are added to it
    /// (a line union, notes only); the copy goes to the trash.
    Both,
}

/// What resolving one copy writes: apply the patches, then the ops in order.
#[derive(Debug, Default)]
pub struct Resolution {
    /// Edits to the original note, applied first.
    pub patches: Vec<Patch>,
    /// File moves, writes and trashes, applied in order after the patches.
    pub ops: Vec<FileOp>,
}

/// The original a conflict copy's path points at, and the tool that named
/// it. `None` for a path that is not a conflict copy.
pub fn original_of(path: &str) -> Option<(String, &'static str)> {
    let (dir, name) = match path.rsplit_once('/') {
        Some((d, n)) => (Some(d), n),
        None => (None, path),
    };
    let (caps, source) = match SYNCTHING.captures(name) {
        Some(c) => (c, "syncthing"),
        None => (CONFLICTED_COPY.captures(name)?, "conflicted copy"),
    };
    let file = format!(
        "{}{}",
        caps["stem"].trim_end(),
        caps.name("ext").map_or("", |e| e.as_str())
    );
    let original = match dir {
        Some(d) => format!("{d}/{file}"),
        None => file,
    };
    Some((original, source))
}

impl Vault {
    /// Every conflict copy in the vault, sorted by path.
    pub fn conflicts(&self) -> Result<Vec<ConflictCopy>, VaultError> {
        Ok(self
            .files()?
            .into_iter()
            .filter(|f| f.kind != FileKind::Folder)
            .filter_map(|f| {
                let (original, source) = original_of(&f.path)?;
                Some(ConflictCopy {
                    original_exists: self.root().join(&original).is_file(),
                    copy: f.path,
                    original,
                    source,
                })
            })
            .collect())
    }

    /// Plan settling conflict copy `copy` by keeping `keep`. Nothing is
    /// written; apply the result's patches, then its ops.
    pub fn plan_resolve(&self, copy: &str, keep: Keep) -> Result<Resolution, EditError> {
        let copy = copy.trim_start_matches("./").trim_start_matches('/');
        let (original, _) = original_of(copy).ok_or_else(|| {
            EditError::Refused(format!(
                "{copy} is not a conflict copy; `monk conflicts` lists them"
            ))
        })?;
        let copy_path = self.vault_path(copy, None)?;
        if !copy_path.is_file() {
            return Err(EditError::Refused(format!(
                "{copy} is not a file in the vault"
            )));
        }
        let orig_path = self.vault_path(&original, None)?;
        let copy_bytes = fs::read(&copy_path).map_err(|e| io_err(&copy_path, e))?;
        let orig_bytes = match fs::read(&orig_path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(io_err(&orig_path, e)),
        };
        let is_note = FileKind::of(std::path::Path::new(&original)) == FileKind::Note;
        let mut out = Resolution::default();

        let Some(orig_bytes) = orig_bytes else {
            // Nothing to conflict with any more: the copy takes its place.
            if keep == Keep::Original {
                return Err(EditError::Refused(format!(
                    "{original} no longer exists; keep the copy instead"
                )));
            }
            out.ops.push(FileOp::Move {
                from: copy.to_owned(),
                to: original,
                base_hash: hash_bytes(&copy_bytes),
            });
            return Ok(out);
        };
        let text = |bytes: &[u8], path: &str| {
            String::from_utf8(bytes.to_vec())
                .map_err(|_| EditError::Refused(format!("{path} is not UTF-8 text")))
        };
        match keep {
            Keep::Original => {}
            Keep::Copy if orig_bytes == copy_bytes => {}
            Keep::Copy if is_note => out.patches.push(Patch::new(
                &original,
                &text(&orig_bytes, &original)?,
                text(&copy_bytes, copy)?,
            )),
            Keep::Copy => out.ops.push(FileOp::Put {
                path: original.clone(),
                base_hash: Some(hash_bytes(&orig_bytes)),
                content: copy_bytes,
            }),
            Keep::Both if !is_note => {
                return Err(EditError::Refused(format!(
                    "only notes can keep both sides; keep {original} or the copy"
                )));
            }
            Keep::Both => {
                let a = text(&orig_bytes, &original)?;
                let merged = union_merge(&a, &text(&copy_bytes, copy)?).ok_or_else(|| {
                    EditError::Refused(format!(
                        "{original} is too large to merge line by line; keep one side"
                    ))
                })?;
                if merged != a {
                    out.patches.push(Patch::new(&original, &a, merged));
                }
            }
        }
        out.ops.push(self.plan_trash(copy)?);
        Ok(out)
    }
}

/// Every line of `a`, plus the lines of `b` that `a` lacks, each placed
/// after the lines of `a` it replaced (a line-level union, like git's
/// `merge=union`). `None` if the texts are too large to align.
pub fn union_merge(a: &str, b: &str) -> Option<String> {
    let x: Vec<&str> = a.split_inclusive('\n').collect();
    let y: Vec<&str> = b.split_inclusive('\n').collect();
    let same =
        |p: &str, q: &str| p.trim_end_matches(['\n', '\r']) == q.trim_end_matches(['\n', '\r']);
    let prefix = x.iter().zip(&y).take_while(|(p, q)| same(p, q)).count();
    let suffix = x[prefix..]
        .iter()
        .rev()
        .zip(y[prefix..].iter().rev())
        .take_while(|(p, q)| same(p, q))
        .count();
    let (xs, ys) = (&x[prefix..x.len() - suffix], &y[prefix..y.len() - suffix]);
    let (n, m) = (xs.len(), ys.len());
    if n.saturating_mul(m) > MERGE_CELLS {
        return None;
    }
    // lcs[i][j]: longest common subsequence of xs[i..] and ys[j..].
    let w = m + 1;
    let mut lcs = vec![0u32; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i * w + j] = if same(xs[i], ys[j]) {
                lcs[(i + 1) * w + j + 1] + 1
            } else {
                lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
            };
        }
    }
    let mut lines: Vec<&str> = x[..prefix].to_vec();
    let (mut only_a, mut only_b) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && same(xs[i], ys[j]) {
            lines.append(&mut only_a);
            lines.append(&mut only_b);
            lines.push(xs[i]);
            (i, j) = (i + 1, j + 1);
        } else if j == m || (i < n && lcs[(i + 1) * w + j] >= lcs[i * w + j + 1]) {
            only_a.push(xs[i]);
            i += 1;
        } else {
            only_b.push(ys[j]);
            j += 1;
        }
    }
    lines.append(&mut only_a);
    lines.append(&mut only_b);
    lines.extend_from_slice(&x[x.len() - suffix..]);

    let newline = if a.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(a.len() + b.len());
    for (k, line) in lines.iter().enumerate() {
        out.push_str(line);
        if k + 1 < lines.len() && !line.ends_with('\n') {
            out.push_str(newline);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Applied;

    #[test]
    fn recognizes_conflict_copies() {
        for (copy, original, source) in [
            (
                "Notes/Plan.sync-conflict-20261208-153000-ABCDEFG.md",
                "Notes/Plan.md",
                "syncthing",
            ),
            (
                "Plan (Tristan's conflicted copy 2026-12-08).md",
                "Plan.md",
                "conflicted copy",
            ),
            (
                "Plan (conflicted copy 2026-12-08 153000).md",
                "Plan.md",
                "conflicted copy",
            ),
            (
                "a/Plan (Conflicted copy laptop 202612081530).md",
                "a/Plan.md",
                "conflicted copy",
            ),
            (
                "img (conflicted copy origin-main 2026-12-08 1530).png",
                "img.png",
                "conflicted copy",
            ),
        ] {
            assert_eq!(
                original_of(copy),
                Some((original.to_owned(), source)),
                "{copy}"
            );
        }
        for not in [
            "Plan.md",
            "Plan 2.md",
            "Plan (copy).md",
            "My conflicted copy.md",
        ] {
            assert_eq!(original_of(not), None, "{not}");
        }
    }

    #[test]
    fn union_keeps_every_line_once() {
        assert_eq!(
            union_merge("a\nb\nc\n", "a\nB\nc\nd\n").unwrap(),
            "a\nb\nB\nc\nd\n"
        );
        assert_eq!(union_merge("same\n", "same\n").unwrap(), "same\n");
        // A missing final newline does not glue two lines together.
        assert_eq!(union_merge("a\nb", "a\nc").unwrap(), "a\nb\nc");
        assert_eq!(union_merge("x\r\ny", "x\r\nz").unwrap(), "x\r\ny\r\nz");
        assert_eq!(union_merge("", "new\n").unwrap(), "new\n");
    }

    #[test]
    fn resolves_by_reviewed_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("Plan.md"), "a\nb\n").unwrap();
        let copy = "Plan (conflicted copy 2026-12-08).md";
        fs::write(root.join(copy), "a\nc\n").unwrap();
        fs::write(
            root.join("Gone.sync-conflict-20261208-153000-X.md"),
            "late\n",
        )
        .unwrap();
        let vault = Vault::open(root).unwrap();

        let found = vault.conflicts().unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].original, "Gone.md");
        assert!(!found[0].original_exists);
        assert_eq!(found[1].copy, copy);

        // Both: the original gains the copy's line, the copy is trashed.
        let r = vault.plan_resolve(copy, Keep::Both).unwrap();
        assert_eq!(r.patches.len(), 1);
        assert_eq!(r.patches[0].new_text, "a\nb\nc\n");
        assert!(matches!(r.ops[..], [FileOp::Trash { .. }]));
        assert_eq!(
            fs::read_to_string(root.join("Plan.md")).unwrap(),
            "a\nb\n",
            "planning writes nothing"
        );
        for p in &r.patches {
            assert_eq!(vault.apply_patch(p).unwrap(), Applied::Written);
        }
        for op in &r.ops {
            assert_eq!(vault.apply_op(op).unwrap(), Applied::Written);
        }
        assert_eq!(
            fs::read_to_string(root.join("Plan.md")).unwrap(),
            "a\nb\nc\n"
        );
        assert!(!root.join(copy).exists());
        assert!(root.join(".trash").join(copy).exists());

        // An orphaned copy takes the original's place.
        let r = vault
            .plan_resolve("Gone.sync-conflict-20261208-153000-X.md", Keep::Copy)
            .unwrap();
        assert!(matches!(&r.ops[..], [FileOp::Move { to, .. }] if to == "Gone.md"));
        assert!(
            vault
                .plan_resolve("Gone.sync-conflict-20261208-153000-X.md", Keep::Original)
                .is_err()
        );
        assert!(
            vault.plan_resolve("Plan.md", Keep::Copy).is_err(),
            "not a copy"
        );
    }
}
