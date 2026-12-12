//! Renames in the app (docs/vfs.md, ADR 0034): a note or a heading renamed
//! with every link to it rewritten, shown as a [`Plan`] to review first;
//! the links left on old names after a rename made outside Monk; and
//! backlinks grouped by the section they reach. The plans come from
//! `monk-vault`'s refactoring, the same as the CLI's and the agent's.

use monk_core::{Note, NoteId, heading_key};
use monk_vault::diff::line_diff;
use monk_vault::{FileOp, MovePlan, Resolver, Target};
use serde::Serialize;

use crate::research::{Plan, PlannedFile};
use crate::{App, AppError, Backlink};

/// The backlinks that reach one section of a note (or the note itself).
#[derive(Debug, Clone, Serialize)]
pub struct SectionLinks {
    /// The heading the links name, as the note writes it; `None` for links
    /// to the whole note.
    pub heading: Option<String>,
    /// Whether the note has that heading (a link to one it lacks is
    /// broken).
    pub found: bool,
    /// The linking notes, each with the line that links.
    pub links: Vec<Backlink>,
}

impl App {
    /// Plan renaming (or moving) the note at `path` to the vault path `to`
    /// (`.md` is added when missing): the move, and every link that would
    /// stop reaching it rewritten.
    pub fn plan_rename_note(&self, path: &str, to: &str) -> Result<Plan, AppError> {
        let to = to.trim().trim_start_matches('/');
        let to = if to.ends_with(".md") {
            to.to_owned()
        } else {
            format!("{to}.md")
        };
        let notes = self.notes().clone();
        let note = note_at(&notes, path)?;
        let plan = self.vault.plan_rename_note(&notes, &note.id, &to)?;
        Ok(self.review_plan(
            format!("Rename {}", note.title),
            format!("{path} → {to}"),
            plan,
        ))
    }

    /// Plan renaming heading `old` of the note at `path` to `new`, with
    /// every link that reaches it rewritten.
    pub fn plan_rename_heading(&self, path: &str, old: &str, new: &str) -> Result<Plan, AppError> {
        let notes = self.notes().clone();
        let note = note_at(&notes, path)?;
        let plan = self.vault.plan_rename_heading(&notes, &note.id, old, new)?;
        Ok(self.review_plan(
            format!("Rename heading {old}"),
            format!("{} › {old} → {}", note.title, new.trim()),
            plan,
        ))
    }

    /// The links still using a renamed note's old name (after a rename
    /// made outside Monk), as a plan; empty when every link is current.
    pub fn plan_link_fixes(&self) -> Result<Plan, AppError> {
        let Some(relate) = &self.relate else {
            return Ok(Plan::default());
        };
        let renames = monk_graph::queries::former_names(relate)?;
        let notes = self.notes().clone();
        let fixes = self.vault.plan_link_fixes(&notes, &renames)?;
        let n = fixes.patches.len();
        Ok(self.review_plan(
            "Fix links to renamed notes".into(),
            format!("{n} note(s) still link to an old name"),
            MovePlan {
                ops: Vec::new(),
                patches: fixes.patches,
                skipped: fixes.skipped,
            },
        ))
    }

    /// The notes linking to the note at `path`, grouped by the heading
    /// each link names: the whole note first, then its headings in order,
    /// then headings it does not have.
    pub fn backlinks_by_section(&self, path: &str) -> Vec<SectionLinks> {
        let notes = self.notes();
        let Some(target) = notes.iter().find(|n| n.path == path) else {
            return Vec::new();
        };
        let resolver = Resolver::new(&notes);
        // (heading key or "", linking path) -> backlink, first link wins.
        let mut groups: Vec<SectionLinks> = Vec::new();
        for n in notes.iter() {
            for link in &n.links {
                let reaches = matches!(resolver.resolve(&link.target), Target::Note(ref id) if *id == target.id)
                    // `[[#Heading]]` in the note itself.
                    || (n.id == target.id && link.target.is_empty());
                if !reaches || (n.id == target.id && link.heading.is_none()) {
                    continue;
                }
                let g = group_of(&mut groups, target, link.heading.as_deref());
                if groups[g].links.iter().any(|b| b.path == n.path) {
                    continue;
                }
                let line = link.line.and_then(|l| text_line(n, l)).unwrap_or_default();
                groups[g].links.push(Backlink {
                    path: n.path.clone(),
                    title: n.title.clone(),
                    line,
                });
            }
        }
        let order = |g: &SectionLinks| -> (u8, usize) {
            match &g.heading {
                None => (0, 0),
                Some(h) => match target.heading_named(h) {
                    Some(i) => (1, i),
                    None => (2, 0),
                },
            }
        };
        groups.sort_by_key(order);
        for g in &mut groups {
            g.links.sort_by_key(|b| b.title.to_lowercase());
        }
        groups
    }

    /// A [`MovePlan`] as a plan to review: moves first, then the rewritten
    /// notes (hash-checked replacements).
    fn review_plan(&self, title: String, summary: String, plan: MovePlan) -> Plan {
        let mut files = Vec::new();
        for op in plan.ops {
            if let FileOp::Move { to, .. } = &op {
                files.push(PlannedFile {
                    path: to.clone(),
                    new: false,
                    hunks: Vec::new(),
                    op: op.clone(),
                });
            }
        }
        for p in plan.patches {
            let old = self
                .vault
                .read_text(&p.path)
                .map(|(t, _)| t)
                .unwrap_or_default();
            files.push(PlannedFile {
                path: p.path.clone(),
                new: false,
                hunks: if old.is_empty() {
                    p.hunks.clone()
                } else {
                    line_diff(&old, &p.new_text)
                },
                op: FileOp::Put {
                    path: p.path,
                    base_hash: Some(p.base_hash),
                    content: p.new_text.into_bytes(),
                },
            });
        }
        Plan {
            title,
            summary,
            files,
            notes: plan
                .skipped
                .into_iter()
                .map(|s| format!("{}: {}", s.path, s.reason))
                .collect(),
        }
    }
}

/// The index of the group for links naming `heading` (`None`: the whole
/// note), made when it is not there yet.
fn group_of(groups: &mut Vec<SectionLinks>, target: &Note, heading: Option<&str>) -> usize {
    let key = heading.map(heading_key);
    if let Some(i) = groups
        .iter()
        .position(|g| g.heading.as_deref().map(heading_key) == key)
    {
        return i;
    }
    let (heading, found) = match heading {
        Some(h) => match target.heading_named(h) {
            Some(i) => (Some(target.headings[i].text.clone()), true),
            None => (Some(h.to_owned()), false),
        },
        None => (None, true),
    };
    groups.push(SectionLinks {
        heading,
        found,
        links: Vec::new(),
    });
    groups.len() - 1
}

fn note_at<'a>(notes: &'a [Note], path: &str) -> Result<&'a Note, AppError> {
    notes
        .iter()
        .find(|n| n.path == path || n.id == NoteId::from(path))
        .ok_or_else(|| AppError::Invalid(format!("{path} is not a note")))
}

/// File line `line` (from 1) of a note, trimmed and cut to 200 characters.
fn text_line(n: &Note, line: usize) -> Option<String> {
    let i = line.checked_sub(n.body_line)?;
    n.body
        .lines()
        .nth(i)
        .map(|l| l.trim().chars().take(200).collect())
}
