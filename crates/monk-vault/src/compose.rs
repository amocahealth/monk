//! The note composer: merge one note into another, or extract a heading's
//! section into a note of its own. Both are planned in full (every link
//! that has to follow is rewritten) and shown before anything is written.

use std::collections::BTreeSet;

use monk_core::{Note, NoteId};
use serde_json::Value;

use crate::edit::{EditError, FileOp, Patch};
use crate::fix::{Form, rewrite_headed_links};
use crate::{Resolver, Target, Vault, file_stem_for, frontmatter};

/// What a merge or an extract writes, in order: files created, patches,
/// then files trashed.
#[derive(Debug, Clone, Default)]
pub struct ComposePlan {
    /// New notes to write, as `FileOp::Put`s.
    pub create: Vec<FileOp>,
    /// Edits to existing notes: the merged or cut text, and every link that
    /// has to follow.
    pub patches: Vec<Patch>,
    /// Notes to move to the trash.
    pub trash: Vec<FileOp>,
    /// The note created or kept, vault path.
    pub target: String,
}

/// The shortest name that reaches `id` among `notes`.
fn link_name(notes: &[Note], id: &NoteId) -> String {
    let short = id.basename();
    match Resolver::new(notes).resolve(short) {
        Target::Note(found) if &found == id => short.to_owned(),
        _ => id.as_str().to_owned(),
    }
}

fn note<'a>(notes: &'a [Note], id: &NoteId) -> Result<&'a Note, EditError> {
    notes
        .iter()
        .find(|n| &n.id == id)
        .ok_or_else(|| EditError::Refused(format!("no note {}", id.as_str())))
}

/// `a`'s frontmatter with `b`'s added: keys `a` lacks are copied, and
/// lists both have are joined.
fn merge_frontmatter(a_text: &str, a: &Value, b: &Value) -> String {
    let mut text = a_text.to_owned();
    let Value::Object(b) = b else {
        return text;
    };
    for (key, bv) in b {
        let av = a.get(key);
        let merged = match (av, bv) {
            (None | Some(Value::Null), v) => v.clone(),
            (Some(Value::Array(x)), Value::Array(y)) => {
                let mut out = x.clone();
                for item in y {
                    if !out.contains(item) {
                        out.push(item.clone());
                    }
                }
                Value::Array(out)
            }
            _ => continue,
        };
        if av != Some(&merged) {
            text = frontmatter::set_property(&text, key, &merged);
        }
    }
    text
}

/// An ATX heading: level and text.
fn heading(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_end();
    let level = t.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&level) || !t[level..].starts_with([' ', '\t']) {
        return None;
    }
    Some((level, t[level..].trim().trim_end_matches('#').trim()))
}

impl Vault {
    /// Merge note `b` into note `a`: `b`'s text is appended to `a` (its
    /// frontmatter joined to `a`'s), every link to `b` is pointed at `a`
    /// (headings and blocks kept, as `b`'s text now lives in `a`), and `b`
    /// goes to the trash.
    pub fn plan_merge(
        &self,
        notes: &[Note],
        a: &NoteId,
        b: &NoteId,
    ) -> Result<ComposePlan, EditError> {
        if a == b {
            return Err(EditError::Refused(
                "a note cannot be merged into itself".into(),
            ));
        }
        let (na, nb) = (note(notes, a)?, note(notes, b)?);
        let (a_text, _) = self.read_text(&na.path)?;
        let (b_text, _) = self.read_text(&nb.path)?;
        let resolver = Resolver::new(notes);
        let after: Vec<Note> = notes.iter().filter(|n| &n.id != b).cloned().collect();
        let a_name = link_name(&after, a);
        let mut retarget =
            |target: &str, _: Option<&str>, form: Form| -> Option<(String, Option<String>)> {
                match (resolver.resolve(target), form) {
                    (Target::Note(id), Form::Wiki) if &id == b => Some((a_name.clone(), None)),
                    (Target::Note(id), Form::Markdown) if &id == b => {
                        Some((format!("{}.md", a.as_str()), None))
                    }
                    _ => None,
                }
            };

        let b_body = crate::parse::split_frontmatter(&b_text).1;
        let mut merged = merge_frontmatter(&a_text, &na.frontmatter, &nb.frontmatter);
        merged = format!("{}\n\n{}\n", merged.trim_end(), b_body.trim());
        let merged = rewrite_headed_links(&merged, &mut retarget);

        let mut plan = ComposePlan {
            target: na.path.clone(),
            ..ComposePlan::default()
        };
        plan.patches.push(Patch::new(&na.path, &a_text, merged));
        for n in notes.iter().filter(|n| &n.id != a && &n.id != b) {
            if !n
                .links
                .iter()
                .any(|l| matches!(resolver.resolve(&l.target), Target::Note(id) if &id == b))
            {
                continue;
            }
            let (text, _) = self.read_text(&n.path)?;
            let new = rewrite_headed_links(&text, &mut retarget);
            if new != text {
                plan.patches.push(Patch::new(&n.path, &text, new));
            }
        }
        plan.trash.push(self.plan_trash(&nb.path)?);
        Ok(plan)
    }

    /// Move the section under `heading` (to the next heading of the same
    /// or a higher level) of note `id` into a new note in the same folder,
    /// named `title` or the heading. The section is replaced by a link to
    /// the new note; links to the heading, to headings inside the section
    /// and to blocks in it follow.
    pub fn plan_extract(
        &self,
        notes: &[Note],
        id: &NoteId,
        heading_text: &str,
        title: Option<&str>,
    ) -> Result<ComposePlan, EditError> {
        let n = note(notes, id)?;
        let (text, _) = self.read_text(&n.path)?;
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let want = heading_text.trim().trim_start_matches('#').trim();
        let mut fence: Option<&str> = None;
        let mut start: Option<(usize, usize)> = None;
        let mut end = lines.len();
        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            if let Some(m) = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m)) {
                fence = match fence {
                    Some(open) if open == m => None,
                    None => Some(m),
                    other => other,
                };
                continue;
            }
            if fence.is_some() {
                continue;
            }
            let Some((level, text)) = heading(line) else {
                continue;
            };
            match start {
                None if text.eq_ignore_ascii_case(want) => start = Some((i, level)),
                Some((_, l)) if level <= l => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        let Some((first, _)) = start else {
            return Err(EditError::Refused(format!(
                "{} has no heading {want:?}",
                n.path
            )));
        };
        let found = heading(lines[first]).map_or(want, |(_, t)| t).to_owned();
        let title = title
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(&found);
        let stem = file_stem_for(title);
        let folder = n.path.rsplit_once('/').map_or("", |(f, _)| f);
        let new_path = if folder.is_empty() {
            format!("{stem}.md")
        } else {
            format!("{folder}/{stem}.md")
        };
        if self.root().join(&new_path).exists() {
            return Err(EditError::Refused(format!("{new_path} already exists")));
        }
        let new_id = NoteId::from_rel_path(std::path::Path::new(&new_path));

        // What moves: the headings and block ids inside the section.
        let section: String = lines[first + 1..end].concat();
        let moved = crate::parse_note(std::path::Path::new(&new_path), &section);
        let inner: BTreeSet<String> = lines[first + 1..end]
            .iter()
            .filter_map(|l| heading(l).map(|(_, t)| t.to_lowercase()))
            .collect();
        let blocks: BTreeSet<String> = moved.blocks.iter().map(|b| b.id.clone()).collect();

        let mut after: Vec<Note> = notes.to_vec();
        after.push(moved.clone());
        let new_name = link_name(&after, &new_id);
        let resolver = Resolver::new(notes);
        let mut retarget =
            |target: &str, h: Option<&str>, form: Form| -> Option<(String, Option<String>)> {
                let Target::Note(to) = resolver.resolve(target) else {
                    return None;
                };
                let h = h?;
                if &to != id {
                    return None;
                }
                let name = match form {
                    Form::Wiki => new_name.clone(),
                    Form::Markdown => format!("{}.md", new_id.as_str()),
                    Form::Asset => return None,
                };
                let key = h.to_lowercase();
                if key == found.to_lowercase() {
                    Some((name, Some(String::new())))
                } else if inner.contains(&key)
                    || h.strip_prefix('^').is_some_and(|b| blocks.contains(b))
                {
                    Some((name, Some(h.to_owned())))
                } else {
                    None
                }
            };

        let kept: String = lines[..first].concat()
            + &format!("[[{new_name}]]\n")
            + &if end < lines.len() {
                format!("\n{}", lines[end..].concat())
            } else {
                String::new()
            };
        let kept = rewrite_headed_links(&kept, &mut retarget);
        let body = rewrite_headed_links(section.trim_start_matches('\n'), &mut retarget);

        let mut plan = ComposePlan {
            target: new_path.clone(),
            ..ComposePlan::default()
        };
        plan.create.push(FileOp::Put {
            path: new_path,
            base_hash: None,
            content: body.into_bytes(),
        });
        plan.patches.push(Patch::new(&n.path, &text, kept));
        for other in notes.iter().filter(|o| &o.id != id) {
            if !other
                .links
                .iter()
                .any(|l| l.heading.is_some() || l.block.is_some())
            {
                continue;
            }
            let (t, _) = self.read_text(&other.path)?;
            let new = rewrite_headed_links(&t, &mut retarget);
            if new != t {
                plan.patches.push(Patch::new(&other.path, &t, new));
            }
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn vault(files: &[(&str, &str)]) -> (tempfile::TempDir, Vault, Vec<Note>) {
        let dir = tempfile::tempdir().unwrap();
        for (p, t) in files {
            let path = dir.path().join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, t).unwrap();
        }
        let v = Vault::open(dir.path()).unwrap();
        let notes = v.scan().unwrap().notes;
        (dir, v, notes)
    }

    fn apply(v: &Vault, plan: &ComposePlan) {
        for op in plan.create.iter() {
            v.apply_op(op).unwrap();
        }
        for p in &plan.patches {
            assert!(matches!(v.apply_patch(p).unwrap(), crate::Applied::Written));
        }
        for op in &plan.trash {
            v.apply_op(op).unwrap();
        }
    }

    #[test]
    fn merging_keeps_every_link_working() {
        let (dir, v, notes) = vault(&[
            (
                "Ideas/Spice.md",
                "---\ntags: [dune]\nsource: book\n---\n# Spice\n## Uses\nTravel. ^travel\n",
            ),
            (
                "Melange.md",
                "---\ntags: [drug, dune]\nrating: 5\n---\nAddictive. See [[Spice#Uses]].\n",
            ),
            (
                "Essay.md",
                "[[Spice]], [[Spice#Uses]], [[Spice#^travel|travel]] and [s](Ideas/Spice.md#Uses). [[Melange]].",
            ),
        ]);
        let plan = v
            .plan_merge(
                &notes,
                &NoteId::from_rel_path("Melange.md".as_ref()),
                &NoteId::from_rel_path("Ideas/Spice.md".as_ref()),
            )
            .unwrap();
        assert_eq!(plan.target, "Melange.md");
        apply(&v, &plan);
        let melange = fs::read_to_string(dir.path().join("Melange.md")).unwrap();
        assert_eq!(
            melange,
            "---\ntags: [drug, dune]\nrating: 5\nsource: book\n---\nAddictive. See [[Melange#Uses]].\n\n# Spice\n## Uses\nTravel. ^travel\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Essay.md")).unwrap(),
            "[[Melange]], [[Melange#Uses]], [[Melange#^travel|travel]] and [s](Melange.md#Uses). [[Melange]]."
        );
        assert!(!dir.path().join("Ideas/Spice.md").exists());
        assert!(dir.path().join(".trash/Ideas/Spice.md").exists());
        // Every former link still reaches a heading or block that exists.
        let after = v.scan().unwrap().notes;
        let m = after.iter().find(|n| n.path == "Melange.md").unwrap();
        assert!(m.blocks.iter().any(|b| b.id == "travel"));
        assert!(m.body.contains("## Uses"));
    }

    #[test]
    fn extracting_a_heading_moves_its_links() {
        let (dir, v, notes) = vault(&[
            (
                "Notes/Plan.md",
                "# Plan\nIntro.\n## Budget\nMoney. ^cost\n### Detail\nMore.\n```\n# not a heading\n```\n## Next\nAfter.\n",
            ),
            (
                "Essay.md",
                "[[Plan#Budget]] [[Plan#Detail|d]] [[Plan#^cost]] [[Plan#Next]] [[Plan]] [b](Notes/Plan.md#Budget)",
            ),
        ]);
        let plan = v
            .plan_extract(
                &notes,
                &NoteId::from_rel_path("Notes/Plan.md".as_ref()),
                "budget",
                None,
            )
            .unwrap();
        assert_eq!(plan.target, "Notes/Budget.md");
        apply(&v, &plan);
        assert_eq!(
            fs::read_to_string(dir.path().join("Notes/Budget.md")).unwrap(),
            "Money. ^cost\n### Detail\nMore.\n```\n# not a heading\n```\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Notes/Plan.md")).unwrap(),
            "# Plan\nIntro.\n[[Budget]]\n\n## Next\nAfter.\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Essay.md")).unwrap(),
            "[[Budget]] [[Budget#Detail|d]] [[Budget#^cost]] [[Plan#Next]] [[Plan]] [b](Notes/Budget.md)"
        );
        assert!(
            v.plan_extract(
                &v.scan().unwrap().notes,
                &NoteId::from_rel_path("Notes/Plan.md".as_ref()),
                "Missing",
                None
            )
            .is_err()
        );
    }
}
