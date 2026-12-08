use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Stable identity of a note: its vault-relative path, `/`-separated,
/// without the `.md` extension. `Projects/Monk.md` -> `Projects/Monk`.
///
/// The id is the merge key in both graphs, so renaming a file changes the
/// note's identity. Rename tracking is a planned feature (see PLAN.md).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NoteId(String);

impl NoteId {
    /// Build an id from a vault-relative path.
    pub fn from_rel_path(rel: &Path) -> Self {
        let joined = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let id = joined
            .strip_suffix(".md")
            .or_else(|| joined.strip_suffix(".MD"))
            .unwrap_or(&joined);
        NoteId(id.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last path segment, which Obsidian-style `[[links]]` usually name.
    pub fn basename(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }
}

impl fmt::Display for NoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for NoteId {
    fn from(s: &str) -> Self {
        NoteId(s.to_owned())
    }
}

/// How a note refers to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    /// `[[Target]]` or `[text](Target.md)`
    Link,
    /// `![[Target]]`
    Embed,
}

impl LinkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LinkKind::Link => "link",
            LinkKind::Embed => "embed",
        }
    }
}

/// An outgoing reference as written in the note, before resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The target as written, e.g. `Monk` in `[[Monk#Goals|the plan]]`.
    pub target: String,
    pub heading: Option<String>,
    pub alias: Option<String>,
    pub kind: LinkKind,
}

/// A parsed Markdown note. The file on disk is the source of truth; this is
/// a read-only projection of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteId,
    /// Vault-relative path with `/` separators, extension included.
    pub path: String,
    pub title: String,
    /// Lower-cased, without the leading `#`, de-duplicated, sorted.
    pub tags: Vec<String>,
    /// Alternative names from the `aliases` frontmatter key.
    pub aliases: Vec<String>,
    pub links: Vec<Link>,
    /// Frontmatter as JSON (`null` when the note has none).
    pub frontmatter: serde_json::Value,
    /// Body without the frontmatter block.
    pub body: String,
    /// BLAKE3 hex digest of the whole file, used to skip unchanged notes.
    pub hash: String,
    pub word_count: usize,
    /// Last modification time, milliseconds since the Unix epoch, when known.
    #[serde(default)]
    pub mtime: Option<i64>,
}
