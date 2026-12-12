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

    /// The id as a string.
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
    /// A Pandoc citation, `[@key]`: the target is `@key`, resolved through
    /// the `citekey` property (docs/adr/0030).
    Cite,
}

impl LinkKind {
    /// `link`, `embed` or `cite`, as stored in the graph.
    pub fn as_str(self) -> &'static str {
        match self {
            LinkKind::Link => "link",
            LinkKind::Embed => "embed",
            LinkKind::Cite => "cite",
        }
    }
}

/// An outgoing reference as written in the note, before resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The target as written, e.g. `Monk` in `[[Monk#Goals|the plan]]`.
    pub target: String,
    /// `Goals` in `[[Monk#Goals]]`.
    pub heading: Option<String>,
    /// The display text: `the plan` in `[[Monk|the plan]]`.
    pub alias: Option<String>,
    /// A link or an embed.
    pub kind: LinkKind,
    /// The frontmatter property the link is the value of (`author` for
    /// `author: "[[Jane]]"`); `None` for a link in the body.
    #[serde(default)]
    pub via: Option<String>,
    /// The link's position in that property's list, from 0 (a collection's
    /// `items`); `None` in the body and for a single value.
    #[serde(default)]
    pub order: Option<usize>,
    /// `id` in `[[Note#^id]]`: a link to a block of the note.
    #[serde(default)]
    pub block: Option<String>,
    /// For a link to an attachment (`![[image.png]]`, `![](img/a.png)`):
    /// the vault path of the file it reaches, when the scan found one.
    #[serde(default)]
    pub file: Option<String>,
    /// The file line (from 1) the link is on, for a link in the body;
    /// `None` for a link in the frontmatter (its place is `via` and
    /// `order`).
    #[serde(default)]
    pub line: Option<usize>,
}

/// A heading in a note: `## Goals`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    /// Heading level, 1 to 6.
    pub level: usize,
    /// Heading text, without the `#` marks.
    pub text: String,
    /// File line, from 1.
    pub line: usize,
}

fn first_line() -> usize {
    1
}

/// A parsed Markdown note. The file on disk is the source of truth; this is
/// a read-only projection of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// The note's identity, from its path.
    pub id: NoteId,
    /// Vault-relative path with `/` separators, extension included.
    pub path: String,
    /// The frontmatter `title`, else the first `# heading`, else the
    /// file name.
    pub title: String,
    /// Lower-cased, without the leading `#`, de-duplicated, sorted.
    pub tags: Vec<String>,
    /// Alternative names from the `aliases` frontmatter key.
    pub aliases: Vec<String>,
    /// Outgoing links and embeds, in the body and in frontmatter.
    pub links: Vec<Link>,
    /// Frontmatter as JSON (`null` when the note has none).
    pub frontmatter: serde_json::Value,
    /// Body without the frontmatter block.
    pub body: String,
    /// The file line (from 1) of the body's first line.
    #[serde(default = "first_line")]
    pub body_line: usize,
    /// BLAKE3 hex digest of the whole file, used to skip unchanged notes.
    pub hash: String,
    /// Words in the body, code left out.
    pub word_count: usize,
    /// Last modification time, milliseconds since the Unix epoch, when known.
    #[serde(default)]
    pub mtime: Option<i64>,
    /// The `type:` frontmatter value (`Book`), docs/adr/0006.
    #[serde(default)]
    pub note_type: Option<String>,
    /// Frontmatter properties read as their types, in frontmatter order;
    /// `tags`, `aliases` and `type` are left to their own fields. Types come
    /// from the value until a scan applies the vault's (`types.json`) and the
    /// note type's.
    #[serde(default)]
    pub props: Vec<crate::Property>,
    /// The YAML of each ` ```base ` block in the body, in order: views
    /// embedded in the note.
    #[serde(default)]
    pub base_blocks: Vec<String>,
    /// The note's tasks (`- [ ] …` list items outside code), in order.
    #[serde(default)]
    pub tasks: Vec<Task>,
    /// Blocks with an id (`^id` at the end of a paragraph or list item), in
    /// order.
    #[serde(default)]
    pub blocks: Vec<Block>,
    /// The note's ATX headings, in order; those in the frontmatter, code or
    /// `%%comments%%` are left out.
    #[serde(default)]
    pub headings: Vec<Heading>,
    /// Callout kinds (`> [!note]` → `note`), lower-cased, in order.
    #[serde(default)]
    pub callouts: Vec<String>,
    /// Footnote labels defined (`[^1]: …` → `1`), in order.
    #[serde(default)]
    pub footnotes: Vec<String>,
    /// Highlighted text (`==text==`), in order.
    #[serde(default)]
    pub highlights: Vec<String>,
    /// The days the note is on: as a daily note, through a date property,
    /// or a link to a daily note. Filled in by a scan, which knows the
    /// vault's daily-note settings.
    #[serde(default)]
    pub days: Vec<DayRef>,
}

impl Note {
    /// The graph id of each heading, in order (docs/data-model.md):
    /// `<note id>#<text>`; a text the note has used before gets ` (2)`,
    /// ` (3)`, … (the first id not taken).
    pub fn heading_ids(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        self.headings
            .iter()
            .map(|h| {
                let base = format!("{}#{}", self.id, h.text);
                let mut id = base.clone();
                let mut k = 2;
                while !seen.insert(id.clone()) {
                    id = format!("{base} ({k})");
                    k += 1;
                }
                id
            })
            .collect()
    }

    /// The index in [`Note::headings`] of the section `line` is in: the
    /// last heading at or above it.
    pub fn section_at(&self, line: usize) -> Option<usize> {
        self.headings.iter().rposition(|h| h.line <= line)
    }

    /// The file lines of heading `i`'s section: from its heading line to
    /// the line before the next heading of the same or a higher level
    /// (`None`: to the end of the file).
    pub fn section_span(&self, i: usize) -> (usize, Option<usize>) {
        let h = &self.headings[i];
        let end = self.headings[i + 1..]
            .iter()
            .find(|n| n.level <= h.level)
            .map(|n| n.line - 1);
        (h.line, end)
    }

    /// The index of the heading `[[Note#text]]` reaches: the first whose
    /// text matches, ignoring case and runs of spaces.
    pub fn heading_named(&self, text: &str) -> Option<usize> {
        let want = heading_key(text);
        self.headings
            .iter()
            .position(|h| heading_key(&h.text) == want)
    }
}

/// A heading's text as links match it: lower-cased, spaces collapsed.
pub fn heading_key(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// A block a link can reach: `Some text ^abc`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    /// `abc`, without the `^`.
    pub id: String,
    /// Line in the file, from 1.
    pub line: usize,
    /// The block's text: its line without the id, or the line before a
    /// lone `^id` line (after a table, quote or list).
    pub text: String,
}

/// A day a note is on, and how.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DayRef {
    /// `YYYY-MM-DD`.
    pub day: String,
    /// `daily` (the note is that day's daily note), `link` (a link in the
    /// body to that day's note), or the property naming the day.
    pub via: String,
}

/// A task list item: `- [ ] Call Sam 📅 2026-12-10`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    /// Line in the file, from 1.
    pub line: usize,
    /// The character between the brackets, as written (` `, `x`, `/`, …).
    pub mark: String,
    /// What the mark means.
    pub status: TaskStatus,
    /// The text after the checkbox, as written.
    pub text: String,
    /// `📅 YYYY-MM-DD` or `[due:: YYYY-MM-DD]`.
    pub due: Option<String>,
    /// `⏳` or `scheduled::`.
    pub scheduled: Option<String>,
    /// `🛫` or `start::`.
    pub start: Option<String>,
    /// `✅` or `completion::`.
    pub done: Option<String>,
    /// The block id (`^id`) at the end, if any.
    pub block: Option<String>,
}

/// What a task's mark means (the Tasks plugin's defaults).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// ` `
    Todo,
    /// `x` or `X`
    Done,
    /// `/`
    InProgress,
    /// `-`
    Cancelled,
    /// Any other mark.
    Other,
}

impl TaskStatus {
    /// The status a mark stands for.
    pub fn of(mark: char) -> TaskStatus {
        match mark {
            ' ' => TaskStatus::Todo,
            'x' | 'X' => TaskStatus::Done,
            '/' => TaskStatus::InProgress,
            '-' => TaskStatus::Cancelled,
            _ => TaskStatus::Other,
        }
    }

    /// `todo`, `done`, `in_progress`, `cancelled` or `other`.
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Todo => "todo",
            TaskStatus::Done => "done",
            TaskStatus::InProgress => "in_progress",
            TaskStatus::Cancelled => "cancelled",
            TaskStatus::Other => "other",
        }
    }

    /// Done or cancelled: nothing left to do.
    pub fn is_closed(self) -> bool {
        matches!(self, TaskStatus::Done | TaskStatus::Cancelled)
    }
}
