//! Whole-vault (or part-of-vault) exports: a Markdown bundle, the notes
//! and the attachments they use copied as they are, checked afterwards so
//! every link that worked in the vault still works in the bundle; and one
//! JSON file of notes, properties, links and tasks for other tools.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use monk_core::Note;
use monk_vault::{FileIndex, Resolver, Target, Vault};
use serde_json::{Value, json};

use crate::PublishError;

/// The version of the JSON export's shape (docs/cli.md).
pub const JSON_VERSION: u32 = 1;

/// The notes in `folder` (and below it) that have `tag` (or a tag nested
/// under it); all notes when both are `None`.
pub fn select<'a>(notes: &'a [Note], folder: Option<&str>, tag: Option<&str>) -> Vec<&'a Note> {
    let folder = folder.map(|f| f.trim_matches('/'));
    let tag = tag.map(|t| t.trim_start_matches('#').to_lowercase());
    notes
        .iter()
        .filter(|n| folder.is_none_or(|f| f.is_empty() || n.path.starts_with(&format!("{f}/"))))
        .filter(|n| {
            tag.as_deref().is_none_or(|t| {
                n.tags
                    .iter()
                    .any(|g| g == t || g.strip_prefix(t).is_some_and(|r| r.starts_with('/')))
            })
        })
        .collect()
}

/// What [`bundle`] copied, and the links that do not survive the copy.
#[derive(Debug, Default)]
pub struct BundleReport {
    /// Notes copied.
    pub notes: usize,
    /// Attachments copied.
    pub files: usize,
    /// `(note, link)`: links to notes left out of the bundle.
    pub outside: Vec<(String, String)>,
    /// `(note, link)`: links that worked in the vault and reach something
    /// else, or nothing, in the bundle. Empty unless something is wrong.
    pub broken: Vec<(String, String)>,
}

/// Copy `selected` and the attachments they link or embed to `dest`, a
/// new or empty folder outside the vault; then check the bundle's links.
pub fn bundle(
    vault: &Vault,
    notes: &[Note],
    selected: &[&Note],
    dest: &Path,
) -> Result<BundleReport, PublishError> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| PublishError::Io { path, source }
    };
    if dest.exists() && fs::read_dir(dest).map_err(io(dest))?.next().is_some() {
        return Err(PublishError::Refused(format!(
            "{} is not empty; a bundle goes to a new or empty folder",
            dest.display()
        )));
    }
    fs::create_dir_all(dest).map_err(io(dest))?;
    let root = vault.root().canonicalize().map_err(io(vault.root()))?;
    let canonical = dest.canonicalize().map_err(io(dest))?;
    if canonical.starts_with(&root) {
        let _ = fs::remove_dir(dest);
        return Err(PublishError::Refused(
            "a bundle goes outside the vault, or the vault would hold a copy of itself".into(),
        ));
    }

    // Attachments the notes link, embed or name in a property, as
    // `monk attachments` counts them.
    let paths: HashSet<&str> = selected.iter().map(|n| n.path.as_str()).collect();
    let used = monk_vault::attachments::attachments(&vault.scan()?.files, notes);
    let mut files: Vec<&str> = used
        .iter()
        .filter(|a| a.used_by.iter().any(|u| paths.contains(u.as_str())))
        .map(|a| a.path.as_str())
        .collect();
    files.extend(
        selected
            .iter()
            .flat_map(|n| n.links.iter().filter_map(|l| l.file.as_deref())),
    );
    files.sort_unstable();
    files.dedup();
    let mut report = BundleReport::default();
    for rel in selected
        .iter()
        .map(|n| n.path.as_str())
        .chain(files.iter().copied())
    {
        let to = dest.join(rel);
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir).map_err(io(dir))?;
        }
        fs::copy(vault.root().join(rel), &to).map_err(io(&to))?;
    }
    report.notes = selected.len();
    report.files = files.len();

    // The check: resolve every link again inside the bundle.
    let copy = Vault::open(dest)?;
    let scan = copy.scan()?;
    let in_vault = Resolver::new(notes);
    let in_bundle = Resolver::new(&scan.notes);
    let bundle_files = FileIndex::new(scan.files.iter().cloned());
    let kept: HashSet<&str> = selected.iter().map(|n| n.id.as_str()).collect();
    for n in selected {
        for l in &n.links {
            if let Some(f) = &l.file {
                if bundle_files.resolve_from(&l.target, &n.path) != Some(f.as_str()) {
                    report.broken.push((n.path.clone(), l.target.clone()));
                }
                continue;
            }
            let Target::Note(before) = in_vault.resolve(&l.target) else {
                continue;
            };
            if !kept.contains(before.as_str()) {
                report.outside.push((n.path.clone(), l.target.clone()));
                continue;
            }
            match in_bundle.resolve(&l.target) {
                Target::Note(after) if after == before => {}
                _ => report.broken.push((n.path.clone(), l.target.clone())),
            }
        }
    }
    Ok(report)
}

/// The notes as one JSON document (shape in docs/cli.md).
pub fn json(notes: &[Note], selected: &[&Note]) -> Value {
    let resolver = Resolver::new(notes);
    let rows: Vec<Value> = selected
        .iter()
        .map(|n| {
            let links: Vec<Value> = n
                .links
                .iter()
                .map(|l| {
                    let to = match (&l.file, resolver.resolve(&l.target)) {
                        (Some(f), _) => json!({ "file": f }),
                        (None, Target::Note(id)) => json!({ "note": id.as_str() }),
                        (None, Target::Missing(_)) => Value::Null,
                    };
                    json!({
                        "target": l.target,
                        "to": to,
                        "kind": l.kind,
                        "heading": l.heading,
                        "block": l.block,
                        "alias": l.alias,
                        "property": l.via,
                    })
                })
                .collect();
            json!({
                "id": n.id.as_str(),
                "path": n.path,
                "title": n.title,
                "type": n.note_type,
                "tags": n.tags,
                "aliases": n.aliases,
                "properties": n.frontmatter,
                "links": links,
                "tasks": n.tasks,
                "blocks": n.blocks,
                "word_count": n.word_count,
                "body": n.body,
            })
        })
        .collect();
    json!({ "format": "monk-export", "version": JSON_VERSION, "notes": rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(files: &[(&str, &str)]) -> (tempfile::TempDir, Vault, Vec<Note>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        for (p, t) in files {
            let path = root.join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, t).unwrap();
        }
        let v = Vault::open(&root).unwrap();
        let notes = v.scan().unwrap().notes;
        (dir, v, notes)
    }

    #[test]
    fn every_link_still_resolves_in_the_bundle() {
        let (dir, v, notes) = vault(&[
            (
                "Books/Dune.md",
                "---\nmap: Other/map.png\n---\n#book [[Herbert]] ![[cover.png]] [[Elsewhere]] [[Nowhere]]",
            ),
            ("Books/img/cover.png", "PNG"),
            ("Other/map.png", "PNG"),
            ("People/Herbert.md", "#person [[Dune]]"),
            ("Other/Elsewhere.md", "x"),
            ("Other/unused.png", "PNG"),
        ]);
        let chosen: Vec<&Note> = select(&notes, None, Some("#book"))
            .into_iter()
            .chain(select(&notes, Some("People"), None))
            .collect();
        assert_eq!(chosen.len(), 2);
        let dest = dir.path().join("out");
        let r = bundle(&v, &notes, &chosen, &dest).unwrap();
        assert_eq!((r.notes, r.files), (2, 2));
        assert!(dest.join("Other/map.png").exists());
        assert!(r.broken.is_empty(), "{:?}", r.broken);
        assert_eq!(
            r.outside,
            [("Books/Dune.md".to_owned(), "Elsewhere".to_owned())]
        );
        assert!(dest.join("Books/img/cover.png").exists());
        assert!(!dest.join("Other/unused.png").exists());
        assert!(bundle(&v, &notes, &chosen, &dest).is_err(), "not empty");
        assert!(
            bundle(&v, &notes, &chosen, &v.root().join("sub")).is_err(),
            "inside the vault"
        );

        let j = json(&notes, &chosen);
        assert_eq!(j["version"], 1);
        let dune = &j["notes"][0];
        assert_eq!(dune["path"], "Books/Dune.md");
        assert_eq!(dune["links"][0]["to"]["note"], "People/Herbert");
        assert_eq!(dune["links"][1]["to"]["file"], "Books/img/cover.png");
        assert_eq!(dune["links"][3]["to"], Value::Null);
    }
}
