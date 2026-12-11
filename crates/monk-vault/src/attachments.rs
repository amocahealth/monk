//! Attachments: which files notes link or embed, which none do, and where
//! a new one goes (Obsidian's "Default location for new attachments").

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use monk_core::{Config, Note};
use serde::Serialize;
use serde_json::Value;

/// Obsidian's app settings, relative to the vault root.
pub const OBSIDIAN_APP_JSON: &str = ".obsidian/app.json";

/// Where new attachments go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "folder", rename_all = "snake_case")]
pub enum AttachmentFolder {
    /// The vault root (`/`).
    Root,
    /// The folder of the note they are added to (`./`).
    NoteFolder,
    /// A folder inside the note's folder (`./assets`).
    InNoteFolder(String),
    /// One folder for the vault.
    Folder(String),
}

impl AttachmentFolder {
    /// From `.obsidian/app.json`'s `attachmentFolderPath`, else `[vault]
    /// attachments_folder`.
    pub fn load(root: &Path, config: &Config) -> AttachmentFolder {
        let obsidian = fs::read_to_string(root.join(OBSIDIAN_APP_JSON))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.get("attachmentFolderPath")?.as_str().map(str::to_owned));
        AttachmentFolder::parse(
            obsidian
                .as_deref()
                .unwrap_or(&config.vault.attachments_folder),
        )
    }

    /// From a setting in Obsidian's form: empty or `/` is the root, `./` the
    /// note's folder, `./sub` a folder inside it, anything else one folder.
    pub fn parse(setting: &str) -> AttachmentFolder {
        let s = setting.trim();
        match s {
            "" | "/" => AttachmentFolder::Root,
            "." | "./" => AttachmentFolder::NoteFolder,
            s => match s.strip_prefix("./") {
                Some(sub) => AttachmentFolder::InNoteFolder(sub.trim_matches('/').to_owned()),
                None => AttachmentFolder::Folder(s.trim_matches('/').to_owned()),
            },
        }
    }

    /// In words, for reports.
    pub fn describe(&self) -> String {
        match self {
            AttachmentFolder::Root => "the vault root".into(),
            AttachmentFolder::NoteFolder => "the note's folder".into(),
            AttachmentFolder::InNoteFolder(sub) => format!("{sub}/ in the note's folder"),
            AttachmentFolder::Folder(f) => format!("{f}/"),
        }
    }

    /// The folder (vault path, empty for the root) for an attachment added
    /// to the note at `note_path`.
    pub fn folder_for(&self, note_path: &str) -> String {
        let note_folder = note_path.rsplit_once('/').map_or("", |(f, _)| f);
        let join = |a: &str, b: &str| match (a.is_empty(), b.is_empty()) {
            (true, _) => b.to_owned(),
            (_, true) => a.to_owned(),
            _ => format!("{a}/{b}"),
        };
        match self {
            AttachmentFolder::Root => String::new(),
            AttachmentFolder::NoteFolder => note_folder.to_owned(),
            AttachmentFolder::InNoteFolder(sub) => join(note_folder, sub),
            AttachmentFolder::Folder(f) => f.clone(),
        }
    }
}

/// An attachment and the notes that link or embed it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Attachment {
    /// Vault path of the file.
    pub path: String,
    /// Vault paths of the notes that use it; empty if none do.
    pub used_by: Vec<String>,
}

/// The files that are not notes, `.base` or `.canvas` files, with the notes
/// that reach them: by a link or embed, or by a property whose value is the
/// file's vault path (`cover: Attachments/dune.svg`, which a `.base` view
/// shows as an image).
pub fn attachments(files: &[String], notes: &[Note]) -> Vec<Attachment> {
    let mut by_path: BTreeMap<&str, Vec<String>> = files
        .iter()
        .filter(|f| {
            let lower = f.to_ascii_lowercase();
            !(lower.ends_with(".base") || lower.ends_with(".canvas"))
        })
        .map(|f| (f.as_str(), Vec::new()))
        .collect();
    for n in notes {
        let linked = n.links.iter().filter_map(|l| l.file.as_deref());
        let mut named = Vec::new();
        if let Value::Object(props) = &n.frontmatter {
            for v in props.values() {
                match v {
                    Value::String(s) => named.push(s.as_str()),
                    Value::Array(items) => named.extend(items.iter().filter_map(Value::as_str)),
                    _ => {}
                }
            }
        }
        let named = named
            .into_iter()
            .map(|s| s.trim().trim_start_matches("./").trim_start_matches('/'));
        for f in linked.chain(named) {
            if let Some(users) = by_path.get_mut(f)
                && !users.contains(&n.path)
            {
                users.push(n.path.clone());
            }
        }
    }
    by_path
        .into_iter()
        .map(|(path, used_by)| Attachment {
            path: path.to_owned(),
            used_by,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_settings() {
        let f = |s: &str, note: &str| AttachmentFolder::parse(s).folder_for(note);
        assert_eq!(f("", "Books/Dune.md"), "");
        assert_eq!(f("/", "Books/Dune.md"), "");
        assert_eq!(f("./", "Books/Dune.md"), "Books");
        assert_eq!(f("./assets/", "Books/Dune.md"), "Books/assets");
        assert_eq!(f("./assets", "Dune.md"), "assets");
        assert_eq!(f("Attachments", "Books/Dune.md"), "Attachments");

        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.vault.attachments_folder = "Files".into();
        assert_eq!(
            AttachmentFolder::load(dir.path(), &config),
            AttachmentFolder::Folder("Files".into())
        );
        fs::create_dir_all(dir.path().join(".obsidian")).unwrap();
        fs::write(
            dir.path().join(OBSIDIAN_APP_JSON),
            r#"{"attachmentFolderPath": "./"}"#,
        )
        .unwrap();
        assert_eq!(
            AttachmentFolder::load(dir.path(), &config),
            AttachmentFolder::NoteFolder
        );
    }

    #[test]
    fn used_and_orphaned() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("img")).unwrap();
        for f in [
            "img/a.png",
            "img/b.png",
            "img/c.png",
            "doc.pdf",
            "Reading.base",
        ] {
            fs::write(root.join(f), "x").unwrap();
        }
        fs::write(root.join("n.md"), "![[a.png]] [d](./doc.pdf)").unwrap();
        fs::write(root.join("m.md"), "![](img/a.png)").unwrap();
        fs::write(root.join("p.md"), "---\ncover: img/b.png\n---\nA cover.").unwrap();
        let scan = crate::Vault::open(root).unwrap().scan().unwrap();
        let got: Vec<_> = attachments(&scan.files, &scan.notes)
            .into_iter()
            .map(|a| (a.path, a.used_by))
            .collect();
        assert_eq!(
            got,
            [
                ("doc.pdf".to_owned(), vec!["n.md".to_owned()]),
                (
                    "img/a.png".to_owned(),
                    vec!["m.md".to_owned(), "n.md".to_owned()]
                ),
                ("img/b.png".to_owned(), vec!["p.md".to_owned()]),
                ("img/c.png".to_owned(), vec![]),
            ]
        );
    }
}
