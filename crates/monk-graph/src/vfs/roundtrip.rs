//! The round-trip table (docs/vfs.md): which graph changes become which
//! file edits. It is closed: a change it does not list is refused with its
//! element and the reason, and a write with any refusal writes nothing.
//!
//! | Graph change | File edit |
//! |---|---|
//! | `CREATE (:Note {id or path, title, type, tags, aliases, body, p_*})` | a new note |
//! | delete a `Note` | the file goes to `.trash/` |
//! | `SET n.id` / `n.path` | the note is renamed and links to it rewritten |
//! | `SET`/`REMOVE` `n.title`, `n.type`, `n.aliases`, `n.p_<key>` | its frontmatter |
//! | `SET n.tags` | frontmatter `tags` (a tag written in the body is refused) |
//! | `SET n.body` | the body; the frontmatter stays |
//! | `TAGGED` created / deleted | frontmatter `tags` |
//! | `LINKS_TO` created | `[[link]]` appended, or added to the property `via` names |
//! | `LINKS_TO` deleted | the link unlinked on its line (its text stays), or removed from its property |
//! | typed edge (`SUPPORTS`, ...) created / deleted | the property whose type declares it |
//! | `SET h.text` on a `Heading` | the heading renamed and links to it rewritten |
//! | `SET h.level` | the heading's `#`s |
//! | `CREATE (:Note)-[:HAS_HEADING]->(:Heading {text, level})` | a section appended |
//! | `SET t.status` / `t.mark` on a `Task` | the task's checkbox |
//! | only `Entity`, `Observation`, `Session`, `MENTIONS`, `ABOUT`, `FROM` | the graph itself (working memory) |

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use monk_core::{Note, NoteId, TaskStatus, heading_key};
use monk_vault::{
    FileIndex, FileOp, MovePlan, Patch, Relation, Resolver, Target, Vault, frontmatter, parse_note,
    percent_decode,
};
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};

use super::writeback::{Delta, End, NodeCreated, PropChange, WriteError, graph_hashes};
use crate::relate::Relate;
use crate::sync::PROP_PREFIX;

/// Labels and relationships the agent's working memory owns (ADR 0013):
/// a write that touches only these commits to the graph.
pub const AGENT_LABELS: [&str; 3] = ["Entity", "Observation", "Session"];
/// See [`AGENT_LABELS`].
pub const AGENT_RELS: [&str; 3] = ["MENTIONS", "ABOUT", "FROM"];

/// Note properties Monk derives from the file; a write to them is refused.
const DERIVED: [&str; 10] = [
    "hash",
    "props_hash",
    "word_count",
    "indexed_at",
    "frontmatter",
    "base_blocks",
    "callouts",
    "footnotes",
    "highlights",
    "former_ids",
];

/// A Cypher write as file edits, to review and apply with
/// [`Vault::apply_op`] (the ops first) and [`Vault::apply_patch`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct WritePlan {
    /// New notes, moves and trashes, in order.
    #[serde(skip)]
    pub ops: Vec<FileOp>,
    /// Edits to notes that exist (after the moves: a patch to a moved note
    /// carries its new path).
    #[serde(skip)]
    pub patches: Vec<Patch>,
    /// Changes that do not round-trip to Markdown. Any refusal means
    /// nothing is written.
    pub refused: Vec<Refusal>,
    /// What else follows from the edits (links that will reach a missing
    /// note, ...).
    pub notices: Vec<String>,
    /// The write touched only the agent's working memory: it commits to the
    /// graph itself, and no file changes.
    pub graph_only: bool,
    /// How many graph elements the write changed.
    pub changes: usize,
}

/// One change the round-trip table does not take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refusal {
    /// The element: `(:Note "Ideas") SET word_count`, `[:HAS_TASK]`, ...
    pub element: String,
    /// Why, and what to do instead.
    pub reason: String,
}

impl WritePlan {
    /// Whether there are file edits and nothing refused.
    pub fn is_applicable(&self) -> bool {
        self.refused.is_empty()
            && !self.graph_only
            && (!self.ops.is_empty() || !self.patches.is_empty())
    }

    /// One line: what the plan writes, or why it writes nothing.
    pub fn summary(&self) -> String {
        if self.graph_only {
            return format!(
                "{} working-memory change(s): written to the graph",
                self.changes
            );
        }
        if !self.refused.is_empty() {
            return format!(
                "refused: {} of {} change(s) do not round-trip to Markdown; nothing is written",
                self.refused.len(),
                self.changes
            );
        }
        if self.ops.is_empty() && self.patches.is_empty() {
            return "the write changes nothing".into();
        }
        let mut parts = Vec::new();
        let count = |f: fn(&FileOp) -> bool| self.ops.iter().filter(|o| f(o)).count();
        let (new, moved, trashed) = (
            count(|o| matches!(o, FileOp::Put { .. })),
            count(|o| matches!(o, FileOp::Move { .. })),
            count(|o| matches!(o, FileOp::Trash { .. })),
        );
        if new > 0 {
            parts.push(format!("{new} new note(s)"));
        }
        if moved > 0 {
            parts.push(format!("{moved} rename(s)"));
        }
        if trashed > 0 {
            parts.push(format!("{trashed} to the trash"));
        }
        if !self.patches.is_empty() {
            parts.push(format!("{} note(s) edited", self.patches.len()));
        }
        parts.join(", ")
    }
}

/// What a link reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reach {
    Note(String),
    Missing(String),
    File(String),
}

/// One edit to one note's text.
#[derive(Debug, Clone)]
enum Edit {
    /// Remove the link on `line` that reaches `to` (its text stays).
    Unlink {
        line: usize,
        to: Reach,
        embed: bool,
        heading: Option<String>,
        block: Option<String>,
    },
    HeadingLevel {
        line: usize,
        level: usize,
    },
    TaskMark {
        line: usize,
        mark: char,
    },
    TagAdd(String),
    TagDrop(String),
    Set(String, Value),
    Remove(String),
    /// Add a link to a link property (a list when `multiple`).
    LinkAdd {
        key: String,
        link: String,
        multiple: bool,
    },
    /// Remove the links reaching `to` from a link property.
    LinkDrop {
        key: String,
        to: Reach,
    },
    Append(String),
    Body(String),
}

impl Edit {
    /// Line edits go first, on the text as the graph saw it; then the
    /// frontmatter (which moves lines), then appends, then a new body.
    fn rank(&self) -> u8 {
        match self {
            Edit::Unlink { .. } | Edit::HeadingLevel { .. } | Edit::TaskMark { .. } => 0,
            Edit::TagAdd(_)
            | Edit::TagDrop(_)
            | Edit::Set(..)
            | Edit::Remove(_)
            | Edit::LinkAdd { .. }
            | Edit::LinkDrop { .. } => 1,
            Edit::Append(_) => 2,
            Edit::Body(_) => 3,
        }
    }
}

/// A note the plan writes: one that exists, or one the write created.
struct Doc {
    /// The note's id, for one that exists.
    id: Option<String>,
    /// The text as read (empty for a new note).
    text: String,
    /// Whether the write created it.
    new: bool,
    edits: Vec<(String, Edit)>,
}

struct Planner<'a> {
    vault: &'a Vault,
    notes: &'a [Note],
    by_id: HashMap<&'a str, &'a Note>,
    resolver: Resolver<'a>,
    files: FileIndex,
    /// Docs by vault path.
    docs: BTreeMap<String, Doc>,
    /// Created notes: element id to vault path.
    created: HashMap<String, String>,
    trash: Vec<String>,
    /// Created nodes a planned edit took (a new tag or missing note).
    taken: HashSet<String>,
    refused: Vec<Refusal>,
    notices: Vec<String>,
}

/// Map a write's [`Delta`] onto file edits. `notes` and `files` are a
/// fresh scan (`files` lists every file but notes, as [`FileIndex`] takes
/// them). Reads the vault and the graph; writes nothing.
pub fn plan(
    vault: &Vault,
    notes: &[Note],
    files: &[String],
    relate: &Relate,
    delta: &Delta,
) -> Result<WritePlan, WriteError> {
    let mut out = WritePlan {
        changes: delta.len(),
        ..WritePlan::default()
    };
    if delta.is_empty() {
        return Ok(out);
    }
    let deleted: HashSet<&str> = delta
        .deleted_nodes
        .iter()
        .map(|n| n.node.eid.as_str())
        .collect();
    // A relationship deleted with one of its nodes goes with the node.
    let deleted_rels: Vec<_> = delta
        .deleted_rels
        .iter()
        .filter(|r| !deleted.contains(r.from.eid.as_str()) && !deleted.contains(r.to.eid.as_str()))
        .collect();

    // Working memory alone commits; mixed with the projection it is refused.
    let agent_node = |e: &End| {
        !e.labels.is_empty() && e.labels.iter().all(|l| AGENT_LABELS.contains(&l.as_str()))
    };
    let agent_rel = |ty: &str| AGENT_RELS.contains(&ty);
    let mut agent = 0;
    let mut projected = 0;
    let mut tally = |is_agent: bool| if is_agent { agent += 1 } else { projected += 1 };
    delta
        .created_nodes
        .iter()
        .for_each(|n| tally(agent_node(&n.node)));
    delta
        .changed_nodes
        .iter()
        .for_each(|n| tally(agent_node(&n.node)));
    delta
        .deleted_nodes
        .iter()
        .for_each(|n| tally(agent_node(&n.node)));
    delta.replaced.iter().for_each(|n| tally(agent_node(n)));
    delta
        .created_rels
        .iter()
        .for_each(|r| tally(agent_rel(&r.ty)));
    delta
        .changed_rels
        .iter()
        .for_each(|r| tally(agent_rel(&r.ty)));
    deleted_rels.iter().for_each(|r| tally(agent_rel(&r.ty)));
    if projected == 0 {
        out.graph_only = true;
        return Ok(out);
    }
    if agent > 0 {
        out.refused.push(Refusal {
            element: format!("{agent} working-memory and {projected} vault change(s)"),
            reason: "working memory commits to the graph, the vault's projection to files: split the write in two".into(),
        });
        return Ok(out);
    }

    let mut p = Planner {
        vault,
        notes,
        by_id: notes.iter().map(|n| (n.id.as_str(), n)).collect(),
        resolver: Resolver::new(notes),
        files: FileIndex::new(files.iter().cloned()),
        docs: BTreeMap::new(),
        created: HashMap::new(),
        trash: Vec::new(),
        taken: HashSet::new(),
        refused: Vec::new(),
        notices: Vec::new(),
    };

    for n in &delta.replaced {
        p.refuse(
            n.to_string(),
            "its properties were replaced wholesale (`SET n = {...}`): set or remove them one by one",
        );
    }

    // A rename is a write of its own: its plan rewrites other notes.
    if let Some(plan) = p.rename(delta)? {
        if delta.len() > 1 {
            p.refuse(
                "a rename".into(),
                "a rename rewrites the links to it in other notes: run it as a write of its own",
            );
        } else {
            out.ops = plan.ops;
            out.patches = plan.patches;
            for s in plan.skipped {
                p.refuse(s.path, &s.reason);
            }
            out.refused = p.refused;
            return Ok(out);
        }
    }

    // Nodes the write created: notes, headings; tags and missing notes
    // only as the ends of new relationships.
    let mut consumed: HashSet<String> = HashSet::new();
    for n in &delta.created_nodes {
        if n.node.is("Note") {
            p.create_note(n);
        }
    }
    for n in &delta.created_nodes {
        if n.node.is("Heading") {
            let Some(rel) = delta
                .created_rels
                .iter()
                .find(|r| r.ty == "HAS_HEADING" && r.to.eid == n.node.eid)
            else {
                p.refuse(
                    n.node.to_string(),
                    "a heading belongs to a note: CREATE (n:Note {...})-[:HAS_HEADING]->(:Heading {text, level})",
                );
                continue;
            };
            consumed.insert(rel_key(&rel.from, &rel.to, "HAS_HEADING"));
            p.create_heading(n, &rel.from);
        }
    }
    let new_headings: HashSet<&str> = delta
        .created_nodes
        .iter()
        .filter(|n| n.node.is("Heading"))
        .map(|n| n.node.eid.as_str())
        .collect();

    for r in &delta.created_rels {
        if consumed.contains(&rel_key(&r.from, &r.to, &r.ty)) {
            continue;
        }
        if r.ty == "PARENT"
            && (new_headings.contains(r.from.eid.as_str())
                || new_headings.contains(r.to.eid.as_str()))
        {
            continue; // the outline follows from where the section goes
        }
        let element = format!("{}-[:{}]->{}", r.from, r.ty, r.to);
        let Some(path) = p.note_path(&r.from) else {
            p.refuse(element, "it does not start at a note");
            continue;
        };
        match r.ty.as_str() {
            "TAGGED" if r.to.is("Tag") => match &r.to.key {
                Some(tag) => {
                    p.edit(&path, &element, Edit::TagAdd(tag.clone()));
                    p.consume(&r.to.eid);
                }
                None => p.refuse(element, "the tag has no name"),
            },
            "LINKS_TO" => {
                if let Some(bad) = r
                    .props
                    .keys()
                    .find(|k| !["kind", "heading", "block", "alias", "via"].contains(&k.as_str()))
                {
                    p.refuse(element, &format!("`{bad}` is read from where the link is written; give only kind, heading, block, alias or via"));
                    continue;
                }
                let kind = r
                    .props
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("link");
                if !matches!(kind, "link" | "embed") {
                    p.refuse(element, "only `link` and `embed` links can be written; a citation is [@key] in the text");
                    continue;
                }
                let Some(link) = p.link_text(&r.to, &r.props, kind == "embed") else {
                    p.refuse(element, "a link reaches a note, a missing note or a file");
                    continue;
                };
                p.consume(&r.to.eid);
                match r.props.get("via").and_then(Value::as_str) {
                    Some(via) => {
                        let multiple = p.multiple(&path, via);
                        p.edit(
                            &path,
                            &element,
                            Edit::LinkAdd {
                                key: via.to_owned(),
                                link,
                                multiple,
                            },
                        );
                    }
                    None => p.edit(&path, &element, Edit::Append(link)),
                }
            }
            ty if Relation::parse(ty).is_some() => {
                // Written as the LINKS_TO beside it, when that is created too.
                let via = r.props.get("via").and_then(Value::as_str);
                if delta.created_rels.iter().any(|l| {
                    l.ty == "LINKS_TO"
                        && l.from.eid == r.from.eid
                        && l.to.eid == r.to.eid
                        && l.props.get("via").and_then(Value::as_str) == via
                        && via.is_some()
                }) {
                    continue;
                }
                if !r.to.is("Note") || p.note_path(&r.to).is_none() {
                    p.refuse(element, "a typed relation goes between notes");
                    continue;
                }
                let Some(key) = p.relation_property(&path, ty, via) else {
                    p.refuse(element, &format!("no property of this note's type declares relation {ty}: add one to its type in .monk/types/, or create a LINKS_TO with `via`"));
                    continue;
                };
                let Some(link) = p.link_text(&r.to, &Map::new(), false) else {
                    p.refuse(element, "the target is not a note");
                    continue;
                };
                let multiple = p.multiple(&path, &key);
                p.edit(
                    &path,
                    &element,
                    Edit::LinkAdd {
                        key,
                        link,
                        multiple,
                    },
                );
            }
            "REFERS_TO" => p.refuse(
                element,
                "create a LINKS_TO with `heading` or `block` instead",
            ),
            "OF_TYPE" => p.refuse(element, "SET n.type instead"),
            other => p.refuse(element, &format!("{other} is derived from the note's text")),
        }
    }

    // Created nodes nothing above took.
    for n in &delta.created_nodes {
        if n.node.is("Note") || n.node.is("Heading") {
            continue;
        }
        if !p.taken.contains(&n.node.eid) {
            let reason = if n.node.is("Tag") || n.node.is("Missing") {
                "it exists only as the end of a tag or a link: create that relationship with it"
            } else {
                "this label is derived from the vault and cannot be created"
            };
            p.refuse(n.node.to_string(), reason);
        }
    }

    for n in &delta.changed_nodes {
        p.change_node(&n.node, &n.labels_after, &n.props);
    }

    for n in &delta.deleted_nodes {
        let e = &n.node;
        if e.is("Note") {
            match n.props.get("path").and_then(Value::as_str) {
                Some(path) => p.trash_note(e, path),
                None => p.refuse(e.to_string(), "the note has no path"),
            }
        } else if ["Tag", "Missing", "Type", "Date", "File"]
            .iter()
            .any(|l| e.is(l))
        {
            // Derived: what it means is in its relationships, below.
        } else {
            p.refuse(e.to_string(), "only a note can be deleted (it goes to the trash); edit the note's text for the rest");
        }
    }
    // Relationships deleted with a derived node are handled one by one; the
    // ones that went with a deleted note were dropped above.
    let all_deleted: Vec<_> = delta
        .deleted_rels
        .iter()
        .filter(|r| {
            !delta
                .deleted_nodes
                .iter()
                .any(|n| n.node.is("Note") && (n.node.eid == r.from.eid || n.node.eid == r.to.eid))
        })
        .collect();
    let mut dropped: HashSet<(String, String, String)> = HashSet::new();
    for r in &all_deleted {
        let element = format!("{}-[:{}]->{}", r.from, r.ty, r.to);
        let Some(path) = p.note_path(&r.from) else {
            p.refuse(element, "it does not start at a note");
            continue;
        };
        let via = r.props.get("via").and_then(Value::as_str);
        match r.ty.as_str() {
            "TAGGED" => match &r.to.key {
                Some(tag) => p.edit(&path, &element, Edit::TagDrop(tag.clone())),
                None => p.refuse(element, "the tag has no name"),
            },
            ty if ty == "LINKS_TO" || Relation::parse(ty).is_some() => {
                let Some(to) = p.reach(&r.to) else {
                    p.refuse(element, "the link reaches nothing Monk can name");
                    continue;
                };
                match via {
                    Some(via) => {
                        let k = (path.clone(), via.to_owned(), format!("{to:?}"));
                        if dropped.insert(k) {
                            p.edit(
                                &path,
                                &element,
                                Edit::LinkDrop {
                                    key: via.to_owned(),
                                    to,
                                },
                            );
                        }
                    }
                    None if ty == "LINKS_TO" => {
                        let kind = r
                            .props
                            .get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or("link");
                        let line = r.props.get("line").and_then(Value::as_u64);
                        match (kind, line) {
                            ("cite", _) => {
                                p.refuse(element, "a citation [@key] is edited in the text")
                            }
                            (_, None) => p.refuse(
                                element,
                                "the graph does not know the link's line: run `monk index`",
                            ),
                            (_, Some(line)) => p.edit(
                                &path,
                                &element,
                                Edit::Unlink {
                                    line: line as usize,
                                    to,
                                    embed: kind == "embed",
                                    heading: r
                                        .props
                                        .get("heading")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                    block: r
                                        .props
                                        .get("block")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                },
                            ),
                        }
                    }
                    // A typed edge from the body (a citation) goes with its link.
                    None if all_deleted.iter().any(|l| {
                        l.ty == "LINKS_TO" && l.from.eid == r.from.eid && l.to.eid == r.to.eid
                    }) => {}
                    None => p.refuse(
                        element,
                        "it comes from a citation in the text: edit the text",
                    ),
                }
            }
            "REFERS_TO"
                if all_deleted.iter().any(|l| {
                    l.ty == "LINKS_TO"
                        && l.from.eid == r.from.eid
                        && l.props.get("line") == r.props.get("line")
                }) => {} // goes with its LINKS_TO
            "REFERS_TO" => p.refuse(element, "delete the LINKS_TO it belongs to"),
            "HAS_HEADING" | "PARENT" => {
                p.refuse(element, "edit the note's text to remove a section")
            }
            other => p.refuse(element, &format!("{other} is derived from the note's text")),
        }
    }

    for r in &delta.changed_rels {
        p.refuse(
            format!("{}-[:{}]->{}", r.from, r.ty, r.to),
            "a relationship's properties are read from the text: delete it and create the new one",
        );
    }

    p.check_graph(relate)?;
    p.finish(&mut out)?;
    Ok(out)
}

/// A key naming a relationship by its ends and type.
fn rel_key(from: &End, to: &End, ty: &str) -> String {
    format!("{}>{}>{ty}", from.eid, to.eid)
}

impl<'a> Planner<'a> {
    fn refuse(&mut self, element: String, reason: &str) {
        self.refused.push(Refusal {
            element,
            reason: reason.to_owned(),
        });
    }

    fn consume(&mut self, eid: &str) {
        self.taken.insert(eid.to_owned());
    }

    /// The vault path of a note end: one that exists, or one the write
    /// created.
    fn note_path(&self, e: &End) -> Option<String> {
        if !e.is("Note") {
            return None;
        }
        if let Some(p) = self.created.get(&e.eid) {
            return Some(p.clone());
        }
        e.key
            .as_deref()
            .and_then(|k| self.by_id.get(k))
            .map(|n| n.path.clone())
    }

    fn note_of_path(&self, path: &str) -> Option<&'a Note> {
        self.notes.iter().find(|n| n.path == path)
    }

    /// What an end is, as a link target.
    fn reach(&self, e: &End) -> Option<Reach> {
        let key = e.key.clone()?;
        if e.is("Note") {
            Some(Reach::Note(key))
        } else if e.is("Missing") {
            Some(Reach::Missing(key))
        } else if e.is("File") {
            Some(Reach::File(key))
        } else {
            None
        }
    }

    /// The `[[link]]` to write for an end.
    fn link_text(&self, to: &End, props: &Map<String, Value>, embed: bool) -> Option<String> {
        let target = if to.is("Note") {
            match self.created.get(&to.eid) {
                Some(path) => path.trim_end_matches(".md").to_owned(),
                None => self.link_name(to.key.as_deref()?)?,
            }
        } else if to.is("Missing") || to.is("File") {
            to.key.clone()?
        } else {
            return None;
        };
        let mut s = String::new();
        if embed {
            s.push('!');
        }
        s.push_str("[[");
        s.push_str(&target);
        if let Some(h) = props.get("heading").and_then(Value::as_str) {
            s.push('#');
            s.push_str(h);
        } else if let Some(b) = props.get("block").and_then(Value::as_str) {
            s.push_str("#^");
            s.push_str(b);
        }
        if let Some(a) = props.get("alias").and_then(Value::as_str) {
            s.push('|');
            s.push_str(a);
        }
        s.push_str("]]");
        Some(s)
    }

    /// The shortest name that reaches note `id`: its file name when that
    /// is unambiguous, else its id.
    fn link_name(&self, id: &str) -> Option<String> {
        let note = self.by_id.get(id)?;
        let stem = note.id.as_str().rsplit('/').next().unwrap_or(id);
        Some(
            if self.resolver.resolve(stem) == Target::Note(note.id.clone()) {
                stem.to_owned()
            } else {
                id.to_owned()
            },
        )
    }

    /// Whether property `key` of the note at `path` holds a list.
    fn multiple(&self, path: &str, key: &str) -> bool {
        let Some(note) = self.note_of_path(path) else {
            return false;
        };
        if matches!(note.frontmatter.get(key), Some(Value::Array(_))) {
            return true;
        }
        let schema = self.vault.schema();
        note.note_type
            .as_deref()
            .and_then(|t| schema.type_def(t))
            .and_then(|d| d.property(key))
            .is_some_and(|d| d.multiple)
    }

    /// The property of the note at `path` whose type declares relation
    /// `ty`: `via` when given and it fits, else the only one.
    fn relation_property(&self, path: &str, ty: &str, via: Option<&str>) -> Option<String> {
        let note = self.note_of_path(path)?;
        let schema = self.vault.schema();
        let def = note.note_type.as_deref().and_then(|t| schema.type_def(t));
        let mut keys: Vec<String> = def
            .map(|d| {
                d.properties
                    .iter()
                    .filter(|p| p.relation.is_some_and(|r| r.as_str() == ty))
                    .map(|p| p.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        for p in &note.props {
            if p.relation.as_deref() == Some(ty) && !keys.contains(&p.key) {
                keys.push(p.key.clone());
            }
        }
        match via {
            Some(v) => keys.into_iter().find(|k| k == v),
            None if keys.len() == 1 => keys.pop(),
            None => None,
        }
    }

    /// Queue an edit to the note at `path`.
    fn edit(&mut self, path: &str, element: &str, edit: Edit) {
        if !self.docs.contains_key(path) {
            let id = self.note_of_path(path).map(|n| n.id.to_string());
            match self.vault.read_text(path) {
                Ok((text, _)) => {
                    self.docs.insert(
                        path.to_owned(),
                        Doc {
                            id,
                            text,
                            new: false,
                            edits: Vec::new(),
                        },
                    );
                }
                Err(e) => {
                    self.refuse(element.to_owned(), &format!("cannot read {path}: {e}"));
                    return;
                }
            }
        }
        if let Some(doc) = self.docs.get_mut(path) {
            doc.edits.push((element.to_owned(), edit));
        }
    }

    fn create_note(&mut self, n: &NodeCreated) {
        let element = n.node.to_string();
        if n.node.labels.len() > 1 {
            self.refuse(element, "a note has the one label Note");
            return;
        }
        let id = n.props.get("id").and_then(Value::as_str);
        let path = n.props.get("path").and_then(Value::as_str);
        let path = match (id, path) {
            (_, Some(p)) if !p.ends_with(".md") => {
                return self.refuse(element, "a note's path ends in .md");
            }
            (Some(i), Some(p)) if format!("{i}.md") != p => {
                return self.refuse(element, "its id must be its path without .md");
            }
            (_, Some(p)) => p.to_owned(),
            (Some(i), None) => format!("{i}.md"),
            (None, None) => return self.refuse(element, "give the note an id or a path"),
        };
        let path = path.trim_start_matches('/').to_owned();
        if path.split('/').any(|s| s.starts_with('.') || s.is_empty()) {
            return self.refuse(
                element,
                "the path must be a visible .md path inside the vault",
            );
        }
        match self.vault.file_path(&path) {
            Ok(full) if full.exists() => {
                return self.refuse(element, &format!("{path} exists already"));
            }
            Ok(_) => {}
            Err(_) => return self.refuse(element, "the path is outside the vault"),
        }
        if self.docs.contains_key(&path) {
            return self.refuse(element, &format!("{path} is created twice"));
        }
        let mut text = n
            .props
            .get("body")
            .and_then(Value::as_str)
            .map(|b| format!("{}\n", b.trim_end()))
            .unwrap_or_default();
        for (key, value) in &n.props {
            let fm_key = match key.as_str() {
                "id" | "path" | "body" => continue,
                "title" | "type" | "tags" | "aliases" => key.as_str(),
                k if k.starts_with(PROP_PREFIX) => &k[PROP_PREFIX.len()..],
                k => {
                    self.refuse(
                        format!("{element} {k}"),
                        if DERIVED.contains(&k) {
                            "Monk derives it from the file"
                        } else {
                            "not a note property: frontmatter properties are p_<key>"
                        },
                    );
                    continue;
                }
            };
            if value.is_object() {
                self.refuse(
                    format!("{element} {key}"),
                    "a map cannot be a property value",
                );
                continue;
            }
            text = frontmatter::set_property(&text, fm_key, value);
        }
        self.created.insert(n.node.eid.clone(), path.clone());
        self.docs.insert(
            path,
            Doc {
                id: None,
                text,
                new: true,
                edits: Vec::new(),
            },
        );
    }

    fn create_heading(&mut self, n: &NodeCreated, note: &End) {
        let element = n.node.to_string();
        let Some(path) = self.note_path(note) else {
            return self.refuse(element, "the heading's note is not a note of the vault");
        };
        if let Some(bad) = n
            .props
            .keys()
            .find(|k| !["text", "level"].contains(&k.as_str()))
        {
            return self.refuse(
                format!("{element} {bad}"),
                "a new heading takes text and level; the rest is read from where it is written",
            );
        }
        let Some(text) = n.props.get("text").and_then(Value::as_str).map(str::trim) else {
            return self.refuse(element, "a heading needs text");
        };
        if text.is_empty() || text.contains(['\n', '\r']) {
            return self.refuse(element, "a heading is one line of text");
        }
        let level = n.props.get("level").and_then(Value::as_u64).unwrap_or(2);
        if !(1..=6).contains(&level) {
            return self.refuse(element, "a heading's level is 1 to 6");
        }
        let line = format!("{} {text}", "#".repeat(level as usize));
        self.edit(&path, &element, Edit::Append(line));
    }

    /// `SET n.id`/`n.path` on a note or `SET h.text` on a heading, as the
    /// whole write: plan it with the refactoring the CLI and app use.
    fn rename(&mut self, delta: &Delta) -> Result<Option<MovePlan>, WriteError> {
        let Some(n) = delta.changed_nodes.iter().find(|n| {
            (n.node.is("Note") && n.props.iter().any(|c| c.key == "id" || c.key == "path"))
                || (n.node.is("Heading") && n.props.iter().any(|c| c.key == "text"))
        }) else {
            return Ok(None);
        };
        let element = n.node.to_string();
        let Some(key) = n.node.key.as_deref() else {
            self.refuse(element, "it has no id");
            return Ok(Some(no_plan()));
        };
        if n.node.is("Note") {
            let after = |k: &str| {
                n.props
                    .iter()
                    .find(|c| c.key == k)
                    .and_then(|c| c.after.as_str().map(str::to_owned))
            };
            let others: Vec<&PropChange> = n
                .props
                .iter()
                .filter(|c| c.key != "id" && c.key != "path")
                .collect();
            if !others.is_empty() {
                self.refuse(
                    element,
                    "a rename is a write of its own: set the other properties after it",
                );
                return Ok(Some(no_plan()));
            }
            let to = match (after("id"), after("path")) {
                (Some(i), Some(p)) if format!("{i}.md") != p => {
                    self.refuse(element, "its id must be its path without .md");
                    return Ok(Some(no_plan()));
                }
                (_, Some(p)) => p,
                (Some(i), None) => format!("{i}.md"),
                (None, None) => {
                    self.refuse(element, "a note keeps an id and a path");
                    return Ok(Some(no_plan()));
                }
            };
            return match self
                .vault
                .plan_rename_note(self.notes, &NoteId::from(key), &to)
            {
                Ok(plan) => Ok(Some(plan)),
                Err(e) => {
                    self.refuse(element, &e.to_string());
                    Ok(Some(no_plan()))
                }
            };
        }
        // A heading: its id is `<note id>#<text>`.
        let Some((note, _)) = key.rsplit_once('#') else {
            self.refuse(element, "the heading's id names no note");
            return Ok(Some(no_plan()));
        };
        let c = n
            .props
            .iter()
            .find(|c| c.key == "text")
            .expect("found above");
        if n.props.len() > 1 {
            self.refuse(element, "a heading rename is a write of its own");
            return Ok(Some(no_plan()));
        }
        let (Some(old), Some(new)) = (c.before.as_str(), c.after.as_str()) else {
            self.refuse(element, "a heading keeps its text");
            return Ok(Some(no_plan()));
        };
        match self
            .vault
            .plan_rename_heading(self.notes, &NoteId::from(note), old, new)
        {
            Ok(plan) => Ok(Some(plan)),
            Err(e) => {
                self.refuse(element, &e.to_string());
                Ok(Some(no_plan()))
            }
        }
    }

    fn change_node(&mut self, e: &End, labels_after: &[String], props: &[PropChange]) {
        let element = e.to_string();
        if labels_after != e.labels.as_slice() {
            return self.refuse(
                element,
                "labels are derived from the vault: set n.type to change a note's type",
            );
        }
        if e.is("Note") {
            let Some(path) = self.note_path(e) else {
                return self.refuse(element, "not a note of the vault");
            };
            for c in props {
                let el = format!("{element} SET {}", c.key);
                let edit = match c.key.as_str() {
                    "title" | "type" | "aliases" => Some(set_or_remove(&c.key, &c.after)),
                    "tags" => {
                        let before = string_list(&c.before);
                        let after = string_list(&c.after);
                        for t in after.iter().filter(|t| !before.contains(t)) {
                            self.edit(&path, &el, Edit::TagAdd(t.clone()));
                        }
                        for t in before.iter().filter(|t| !after.contains(t)) {
                            self.edit(&path, &el, Edit::TagDrop(t.clone()));
                        }
                        None
                    }
                    "body" => match c.after.as_str() {
                        Some(b) => Some(Edit::Body(b.to_owned())),
                        None => {
                            self.refuse(
                                el.clone(),
                                "a note keeps a body; set it to '' to empty it",
                            );
                            None
                        }
                    },
                    k if k.starts_with(PROP_PREFIX) => {
                        let name = &k[PROP_PREFIX.len()..];
                        let key = self
                            .note_of_path(&path)
                            .and_then(|n| n.props.iter().find(|p| p.key == name))
                            .map_or(name.to_owned(), |p| p.key.clone());
                        Some(set_or_remove(&key, &c.after))
                    }
                    k if DERIVED.contains(&k) => {
                        self.refuse(el.clone(), "Monk derives it from the file");
                        None
                    }
                    _ => {
                        self.refuse(
                            el.clone(),
                            "not a note property: frontmatter properties are p_<key>",
                        );
                        None
                    }
                };
                if let Some(edit) = edit {
                    if let Edit::Set(_, v) = &edit
                        && v.is_object()
                    {
                        self.refuse(el, "a map cannot be a property value");
                        continue;
                    }
                    self.edit(&path, &el, edit);
                }
            }
        } else if e.is("Heading") {
            // Text renames were planned above; the level is all that is left.
            for c in props {
                let el = format!("{element} SET {}", c.key);
                if c.key != "level" {
                    self.refuse(
                        el,
                        "a heading's text and level are written; the rest is read from where it is",
                    );
                    continue;
                }
                let Some(level) = c.after.as_u64().filter(|l| (1..=6).contains(l)) else {
                    self.refuse(el, "a heading's level is 1 to 6");
                    continue;
                };
                match self.heading_line(e) {
                    Some((path, line)) => self.edit(
                        &path,
                        &el,
                        Edit::HeadingLevel {
                            line,
                            level: level as usize,
                        },
                    ),
                    None => self.refuse(
                        el,
                        "the heading is not in the note any more: run `monk index`",
                    ),
                }
            }
        } else if e.is("Task") {
            let mut mark = None;
            for c in props {
                let el = format!("{element} SET {}", c.key);
                let m = match c.key.as_str() {
                    "status" => c.after.as_str().and_then(status_mark),
                    "mark" => c
                        .after
                        .as_str()
                        .and_then(|m| {
                            let mut ch = m.chars();
                            ch.next().filter(|_| ch.next().is_none())
                        })
                        .filter(|c| !matches!(c, '[' | ']' | '\n')),
                    _ => {
                        self.refuse(
                            el,
                            "a task's status or mark can be set; edit its text in the note",
                        );
                        continue;
                    }
                };
                match m {
                    Some(m) => mark = mark.or(Some((el, m))),
                    None => self.refuse(
                        el,
                        "status is todo, done, in_progress or cancelled; a mark is one character",
                    ),
                }
            }
            if let Some((el, mark)) = mark {
                match self.task_line(e) {
                    Some((path, line)) => self.edit(&path, &el, Edit::TaskMark { line, mark }),
                    None => {
                        self.refuse(el, "the task is not in the note any more: run `monk index`")
                    }
                }
            }
        } else {
            let what = if AGENT_LABELS.iter().any(|l| e.is(l)) {
                "working memory"
            } else {
                "derived from the vault"
            };
            self.refuse(
                element,
                &format!("this node is {what} and cannot be set here"),
            );
        }
    }

    /// The note path and file line of a heading, by its id.
    fn heading_line(&self, e: &End) -> Option<(String, usize)> {
        let key = e.key.as_deref()?;
        let (note_id, _) = key.rsplit_once('#')?;
        let note = self.by_id.get(note_id)?;
        let i = note.heading_ids().iter().position(|h| h == key)?;
        Some((note.path.clone(), note.headings[i].line))
    }

    /// The note path and file line of a task, by its id (`<note>#<n>`).
    fn task_line(&self, e: &End) -> Option<(String, usize)> {
        let key = e.key.as_deref()?;
        let (note_id, ordinal) = key.rsplit_once('#')?;
        let ordinal: usize = ordinal.parse().ok()?;
        let note = self.by_id.get(note_id)?;
        let task = note.tasks.get(ordinal.checked_sub(1)?)?;
        Some((note.path.clone(), task.line))
    }

    fn trash_note(&mut self, e: &End, path: &str) {
        let element = e.to_string();
        match self.vault.plan_trash(path) {
            Ok(_) => {
                if let Some(id) = e.key.as_deref() {
                    let target = Target::Note(NoteId::from(id));
                    let mut from: Vec<String> = self
                        .resolver
                        .resolve_all(self.notes)
                        .into_iter()
                        .filter(|l| l.from.as_str() != id && l.target == target)
                        .map(|l| l.from.to_string())
                        .collect();
                    from.sort();
                    from.dedup();
                    if !from.is_empty() {
                        self.notices.push(format!(
                            "{} note(s) link to {id} and will link to a missing note: {}",
                            from.len(),
                            from.join(", ")
                        ));
                    }
                }
                self.trash.push(path.to_owned());
            }
            Err(err) => self.refuse(element, &err.to_string()),
        }
    }

    /// Refuse when the graph is behind a note the plan edits: its lines
    /// and links would not be the file's.
    fn check_graph(&mut self, relate: &Relate) -> Result<(), WriteError> {
        let ids: Vec<&str> = self
            .docs
            .values()
            .filter_map(|d| d.id.as_deref())
            .chain(self.trash.iter().filter_map(|p| {
                self.notes
                    .iter()
                    .find(|n| &n.path == p)
                    .map(|n| n.id.as_str())
            }))
            .collect();
        let hashes = graph_hashes(relate, &ids)?;
        let mut behind = Vec::new();
        for (path, doc) in &self.docs {
            let Some(id) = &doc.id else { continue };
            let Some(note) = self.by_id.get(id.as_str()) else {
                continue;
            };
            let file = blake3::hash(doc.text.as_bytes()).to_hex().to_string();
            if file != note.hash {
                behind.push((path.clone(), "changed since the vault was read: try again"));
            } else if hashes.get(id.as_str()) != Some(&note.hash) {
                behind.push((path.clone(), "the graph is behind the file: run `monk index` (or keep `monk watch` running) and try again"));
            }
        }
        for (path, why) in behind {
            self.refuse(path, why);
        }
        Ok(())
    }

    /// Apply each note's edits and turn them into ops and patches.
    fn finish(mut self, out: &mut WritePlan) -> Result<(), WriteError> {
        let trashed: BTreeSet<String> = self.trash.iter().cloned().collect();
        let docs = std::mem::take(&mut self.docs);
        for (path, mut doc) in docs {
            if trashed.contains(&path) {
                self.refuse(path.clone(), "the write both edits and deletes this note");
                continue;
            }
            doc.edits.sort_by_key(|(_, e)| e.rank());
            let mut text = doc.text.clone();
            let has_body = doc.edits.iter().any(|(_, e)| matches!(e, Edit::Body(_)));
            if has_body && doc.edits.len() > 1 {
                self.refuse(
                    path.clone(),
                    "a new body is a write of its own: the other edits to this note would be lost",
                );
                continue;
            }
            for (element, edit) in &doc.edits {
                match self.apply(&path, &text, edit) {
                    Ok(t) => text = t,
                    Err(why) => self.refuse(element.clone(), &why),
                }
            }
            if doc.new {
                out.ops.push(FileOp::Put {
                    path,
                    base_hash: None,
                    content: text.into_bytes(),
                });
            } else if text != doc.text {
                out.patches.push(Patch::new(&path, &doc.text, text));
            }
        }
        for path in &self.trash {
            if let Ok(op) = self.vault.plan_trash(path) {
                out.ops.push(op);
            }
        }
        out.refused = self.refused;
        out.notices = self.notices;
        Ok(())
    }

    /// One edit on a note's text.
    fn apply(&self, path: &str, text: &str, edit: &Edit) -> Result<String, String> {
        match edit {
            Edit::Unlink {
                line,
                to,
                embed,
                heading,
                block,
            } => on_line(text, *line, |l| {
                self.unlink(path, l, to, *embed, heading, block)
            }),
            Edit::HeadingLevel { line, level } => on_line(text, *line, |l| {
                let rest = l.trim_start_matches('#');
                (l.len() - rest.len() > 0 && rest.starts_with([' ', '\t']))
                    .then(|| format!("{}{rest}", "#".repeat(*level)))
                    .ok_or_else(|| {
                        "the line is not a heading any more: run `monk index`".to_owned()
                    })
            }),
            Edit::TaskMark { line, mark } => on_line(text, *line, |l| {
                let m = TASK.captures(l).ok_or_else(|| {
                    "the line is not a task any more: run `monk index`".to_owned()
                })?;
                let at = m.get(2).expect("group").range();
                Ok(format!("{}{mark}{}", &l[..at.start], &l[at.end..]))
            }),
            Edit::TagAdd(tag) => {
                let mut tags = fm_list(path, text, "tags");
                if tags.iter().any(|t| tag_key(t) == tag_key(tag)) {
                    return Ok(text.to_owned());
                }
                tags.push(tag.trim_start_matches('#').to_owned());
                Ok(frontmatter::set_property(text, "tags", &Value::from(tags)))
            }
            Edit::TagDrop(tag) => {
                let tags = fm_list(path, text, "tags");
                let kept: Vec<String> = tags
                    .iter()
                    .filter(|t| tag_key(t) != tag_key(tag))
                    .cloned()
                    .collect();
                if kept.len() == tags.len() {
                    return Err(format!(
                        "#{tag} is written in the body, not the frontmatter: edit the text"
                    ));
                }
                Ok(if kept.is_empty() {
                    frontmatter::remove_property(text, "tags")
                } else {
                    frontmatter::set_property(text, "tags", &Value::from(kept))
                })
            }
            Edit::Set(key, value) => Ok(frontmatter::set_property(text, key, value)),
            Edit::Remove(key) => {
                let fm = parse_note(Path::new(path), text).frontmatter;
                if fm.get(key).is_none() {
                    return Err(if key == "title" {
                        "the title comes from the first heading or the file name: rename the note or its heading".into()
                    } else {
                        format!("{key} is not in the frontmatter")
                    });
                }
                Ok(frontmatter::remove_property(text, key))
            }
            Edit::LinkAdd {
                key,
                link,
                multiple,
            } => {
                let fm = parse_note(Path::new(path), text).frontmatter;
                let value = match fm.get(key) {
                    None | Some(Value::Null) if !multiple => Value::from(link.clone()),
                    None | Some(Value::Null) => Value::from(vec![link.clone()]),
                    Some(Value::Array(items)) => {
                        let mut items = items.clone();
                        items.push(Value::from(link.clone()));
                        Value::Array(items)
                    }
                    Some(Value::String(s)) if s.trim().is_empty() => Value::from(link.clone()),
                    Some(_) => {
                        return Err(format!(
                            "{key} holds one value already: set p_{key} instead"
                        ));
                    }
                };
                Ok(frontmatter::set_property(text, key, &value))
            }
            Edit::LinkDrop { key, to } => {
                let fm = parse_note(Path::new(path), text).frontmatter;
                let reaches =
                    |v: &Value| v.as_str().is_some_and(|s| self.value_reaches(path, s, to));
                match fm.get(key) {
                    Some(Value::Array(items)) => {
                        let kept: Vec<Value> =
                            items.iter().filter(|v| !reaches(v)).cloned().collect();
                        if kept.len() == items.len() {
                            return Err(format!(
                                "{key} has no link to it any more: run `monk index`"
                            ));
                        }
                        Ok(if kept.is_empty() {
                            frontmatter::remove_property(text, key)
                        } else {
                            frontmatter::set_property(text, key, &Value::Array(kept))
                        })
                    }
                    Some(v) if reaches(v) => Ok(frontmatter::remove_property(text, key)),
                    _ => Err(format!(
                        "{key} has no link to it any more: run `monk index`"
                    )),
                }
            }
            Edit::Append(line) => {
                let mut t = text.to_owned();
                let nl = if t.contains("\r\n") { "\r\n" } else { "\n" };
                if !t.is_empty() && !t.ends_with('\n') {
                    t.push_str(nl);
                }
                if !t.is_empty() && !t.ends_with(&format!("{nl}{nl}")) && line.starts_with('#') {
                    t.push_str(nl);
                }
                t.push_str(line);
                t.push_str(nl);
                Ok(t)
            }
            Edit::Body(body) => Ok(frontmatter::replace_body(text, body)),
        }
    }

    /// The line with the first link to `to` unlinked: its text stays, an
    /// embed goes.
    fn unlink(
        &self,
        path: &str,
        line: &str,
        to: &Reach,
        embed: bool,
        heading: &Option<String>,
        block: &Option<String>,
    ) -> Result<String, String> {
        for found in links_in(line) {
            if found.embed != embed
                || found.heading.as_deref().map(heading_key) != heading.as_deref().map(heading_key)
                || found.block != *block
                || !self.target_reaches(path, &found.target, to)
            {
                continue;
            }
            let keep = if found.embed {
                String::new()
            } else {
                found.text
            };
            return Ok(format!(
                "{}{keep}{}",
                &line[..found.range.start],
                &line[found.range.end..]
            ));
        }
        Err("the link is not on its line any more: run `monk index`".into())
    }

    /// Whether a link target as written reaches `to` from the note at `path`.
    fn target_reaches(&self, path: &str, target: &str, to: &Reach) -> bool {
        match to {
            Reach::File(p) => self.files.resolve_from(target, path) == Some(p.as_str()),
            Reach::Note(id) => {
                self.resolver.resolve(target) == Target::Note(NoteId::from(id.as_str()))
            }
            Reach::Missing(name) => {
                matches!(self.resolver.resolve(target), Target::Missing(_))
                    && monk_vault::link_key(target) == monk_vault::link_key(name)
            }
        }
    }

    /// Whether a frontmatter value (`"[[Jane]]"`, `Jane`) reaches `to`.
    fn value_reaches(&self, path: &str, value: &str, to: &Reach) -> bool {
        match links_in(value).into_iter().next() {
            Some(l) => self.target_reaches(path, &l.target, to),
            None => self.target_reaches(path, value.trim(), to),
        }
    }
}

/// A rename that was refused: nothing to move.
fn no_plan() -> MovePlan {
    MovePlan {
        ops: Vec::new(),
        patches: Vec::new(),
        skipped: Vec::new(),
    }
}

fn set_or_remove(key: &str, after: &Value) -> Edit {
    match after {
        Value::Null => Edit::Remove(key.to_owned()),
        Value::Array(a) if a.is_empty() => Edit::Remove(key.to_owned()),
        v => Edit::Set(key.to_owned(), v.clone()),
    }
}

fn string_list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(tag_key).collect(),
        Value::String(s) => vec![tag_key(s)],
        _ => Vec::new(),
    }
}

fn tag_key(t: &str) -> String {
    t.trim().trim_start_matches('#').to_lowercase()
}

/// A frontmatter list (or one comma-separated string) as written.
fn fm_list(path: &str, text: &str, key: &str) -> Vec<String> {
    match parse_note(Path::new(path), text).frontmatter.get(key) {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(Value::String(s)) => s
            .split([',', ' '])
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn status_mark(status: &str) -> Option<char> {
    let s = match status {
        "todo" => TaskStatus::Todo,
        "done" => TaskStatus::Done,
        "in_progress" => TaskStatus::InProgress,
        "cancelled" => TaskStatus::Cancelled,
        _ => return None,
    };
    Some(match s {
        TaskStatus::Todo => ' ',
        TaskStatus::Done => 'x',
        TaskStatus::InProgress => '/',
        _ => '-',
    })
}

/// Replace file line `line` (from 1) with what `f` makes of it, keeping
/// its line break.
fn on_line(
    text: &str,
    line: usize,
    f: impl FnOnce(&str) -> Result<String, String>,
) -> Result<String, String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(l) = line.checked_sub(1).and_then(|i| lines.get(i)) else {
        return Err(format!(
            "the note has no line {line} any more: run `monk index`"
        ));
    };
    let body = l.trim_end_matches(['\n', '\r']);
    let mut out = String::with_capacity(text.len() + 8);
    lines[..line - 1].iter().for_each(|l| out.push_str(l));
    out.push_str(&f(body)?);
    out.push_str(&l[body.len()..]);
    lines[line..].iter().for_each(|l| out.push_str(l));
    Ok(out)
}

static TASK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s*(?:>\s*)*(?:[-*+]|\d+[.)])\s+\[)(.)(\])").expect("regex"));
static WIKI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(!?)\[\[([^\[\]\n]+?)\]\]").expect("regex"));
static MD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(!?)\[([^\]\n]*)\]\(\s*(<[^>\n]+>|[^)\s]+)(?:\s+"[^"\n]*")?\s*\)"#)
        .expect("regex")
});

/// A link found in a line of text.
struct Found {
    range: std::ops::Range<usize>,
    embed: bool,
    target: String,
    heading: Option<String>,
    block: Option<String>,
    /// What stays when it is unlinked.
    text: String,
}

/// The wikilinks and Markdown links in `line`, in order.
fn links_in(line: &str) -> Vec<Found> {
    let split = |t: &str| -> (String, Option<String>, Option<String>) {
        match t.split_once('#') {
            Some((name, rest)) => match rest.strip_prefix('^') {
                Some(b) => (name.trim().to_owned(), None, Some(b.trim().to_owned())),
                None => (name.trim().to_owned(), Some(rest.trim().to_owned()), None),
            },
            None => (t.trim().to_owned(), None, None),
        }
    };
    let mut out = Vec::new();
    for m in WIKI.captures_iter(line) {
        let inner = &m[2];
        let (target, alias) = match inner.split_once('|') {
            Some((t, a)) => (t, Some(a.trim().to_owned())),
            None => (inner, None),
        };
        let (target, heading, block) = split(target);
        let text = alias.unwrap_or_else(|| target.clone());
        out.push(Found {
            range: m.get(0).expect("match").range(),
            embed: !m[1].is_empty(),
            target,
            heading,
            block,
            text,
        });
    }
    for m in MD.captures_iter(line) {
        let url = m[3].trim_start_matches('<').trim_end_matches('>');
        if url.contains("://") || url.starts_with("mailto:") {
            continue;
        }
        let (target, heading, block) = split(&percent_decode(url));
        out.push(Found {
            range: m.get(0).expect("match").range(),
            embed: !m[1].is_empty(),
            target,
            heading,
            block,
            text: m[2].to_owned(),
        });
    }
    out.sort_by_key(|f| f.range.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_with_their_parts() {
        let l = links_in(
            "See [[Dune#Plot|the plot]], ![[map.png]] and [notes](Folder/My%20Note.md#^b1).",
        );
        assert_eq!(l.len(), 3);
        assert_eq!(
            (l[0].target.as_str(), l[0].heading.as_deref()),
            ("Dune", Some("Plot"))
        );
        assert_eq!(l[0].text, "the plot");
        assert!(l[1].embed);
        assert_eq!(l[2].target, "Folder/My Note.md");
        assert_eq!(l[2].block.as_deref(), Some("b1"));
        assert_eq!(l[2].text, "notes");
    }

    #[test]
    fn lines_are_edited_in_place() {
        let text = "# A\r\n- [ ] task\r\nend";
        let out = on_line(text, 2, |l| {
            let m = TASK.captures(l).unwrap();
            let at = m.get(2).unwrap().range();
            Ok(format!("{}x{}", &l[..at.start], &l[at.end..]))
        })
        .unwrap();
        assert_eq!(out, "# A\r\n- [x] task\r\nend");
        assert!(on_line(text, 9, |l| Ok(l.to_owned())).is_err());
    }
}
