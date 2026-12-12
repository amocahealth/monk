//! Refactoring that keeps every link true (docs/adr/0034): renaming a note
//! or a heading rewrites the links that reach it. The CLI, the app, the
//! agent and a Cypher write (`monk_graph::vfs`) all plan through here, so
//! a rename means the same thing whoever asks for it. Planning only reads;
//! the plan is reviewed and applied with [`Vault::apply_op`] and
//! [`Vault::apply_patch`].

use monk_core::{Note, NoteId, heading_key};

use crate::edit::{EditError, Patch};
use crate::files::MovePlan;
use crate::fix::{FixSkip, Form, rewrite_headed_links};
use crate::{Resolver, Target, Vault};

impl Vault {
    /// Plan renaming (or moving) note `from` to the vault path `to`, and
    /// rewriting every link that reaches it. The same plan as `monk mv`.
    pub fn plan_rename_note(
        &self,
        notes: &[Note],
        from: &NoteId,
        to: &str,
    ) -> Result<MovePlan, EditError> {
        self.plan_move(notes, from, to)
    }

    /// Plan renaming heading `old` of note `note` to `new`: the heading line
    /// is rewritten, and so is every link that reaches the heading
    /// (`[[Note#Old]]`, `[[Note#Old|alias]]`, `[t](Note.md#Old)`), in any
    /// note. The level and the rest of the note stay as they are. `notes` is
    /// a fresh scan.
    pub fn plan_rename_heading(
        &self,
        notes: &[Note],
        note: &NoteId,
        old: &str,
        new: &str,
    ) -> Result<MovePlan, EditError> {
        let target = notes
            .iter()
            .find(|n| &n.id == note)
            .ok_or_else(|| EditError::Refused(format!("no note {note}")))?;
        let at = target
            .heading_named(old)
            .ok_or_else(|| EditError::Refused(format!("{note} has no heading {old:?}")))?;
        let new = new.trim();
        if new.is_empty() || new.contains(['\n', '\r', '[', ']', '|', '#', '^']) {
            return Err(EditError::Refused(format!(
                "cannot name a heading {new:?}: links cannot reach a heading with # ^ [ ] or |"
            )));
        }
        if heading_key(new) == heading_key(&target.headings[at].text) {
            if new == target.headings[at].text {
                return Err(EditError::Refused(format!(
                    "the heading is already {new:?}"
                )));
            }
        } else if target.heading_named(new).is_some() {
            return Err(EditError::Refused(format!(
                "{note} already has a heading {new:?}; links would reach the first one"
            )));
        }
        let heading = target.headings[at].clone();
        // Only links to the first heading of that name reach this one.
        let reaches = target.heading_named(&heading.text) == Some(at);

        let resolver = Resolver::new(notes);
        let mut plan = MovePlan {
            ops: Vec::new(),
            patches: Vec::new(),
            skipped: Vec::new(),
        };
        let old_key = heading_key(&heading.text);
        for n in notes {
            let links_here = reaches
                && n.links.iter().any(|l| {
                    l.heading
                        .as_deref()
                        .is_some_and(|h| heading_key(h) == old_key)
                        && resolver.resolve(&l.target) == Target::Note(note.clone())
                });
            if !links_here && &n.id != note {
                continue;
            }
            let (text, hash) = self.read_note(n)?;
            if hash != n.hash {
                plan.skipped.push(FixSkip {
                    path: n.path.clone(),
                    reason: "changed since it was scanned; run the command again".into(),
                });
                continue;
            }
            let mut new_text = if links_here {
                rewrite_headed_links(&text, |name, h, form| {
                    if !h.is_some_and(|h| heading_key(h) == old_key)
                        || resolver.resolve(name) != Target::Note(note.clone())
                    {
                        return None;
                    }
                    let name = match form {
                        Form::Markdown => format!("{name}.md"),
                        _ => name.to_owned(),
                    };
                    Some((name, Some(new.to_owned())))
                })
            } else {
                text.clone()
            };
            if &n.id == note {
                new_text = replace_line(&new_text, heading.line, |line| {
                    let marks = line.len() - line.trim_start_matches('#').len();
                    format!("{} {new}", &line[..marks])
                });
                if reaches {
                    new_text = rewrite_own_heading_links(&new_text, &old_key, new);
                }
            }
            if new_text != text {
                plan.patches.push(Patch::new(&n.path, &text, new_text));
            }
        }
        Ok(plan)
    }
}

/// `[[#Old]]` and `[[#Old|alias]]`, a note's links to its own heading,
/// pointed at `new`; not inside code.
fn rewrite_own_heading_links(text: &str, old_key: &str, new: &str) -> String {
    static OWN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(!?\[\[#)([^\[\]|#^]+)((?:\|[^\[\]]*)?\]\])").expect("valid regex")
    });
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m));
        match (fence, marker) {
            (None, Some(m)) => fence = Some(m),
            (Some(open), Some(m)) if open == m => fence = None,
            _ => {}
        }
        if fence.is_some() || marker.is_some() {
            out.push_str(line);
            continue;
        }
        let code: Vec<std::ops::Range<usize>> = crate::parse::INLINE_CODE
            .find_iter(line)
            .map(|m| m.range())
            .collect();
        let mut at = 0;
        for cap in OWN.captures_iter(line) {
            let whole = cap.get(0).expect("group 0");
            let in_code = code
                .iter()
                .any(|c| whole.start() < c.end && c.start < whole.end());
            if in_code || heading_key(&cap[2]) != old_key {
                continue;
            }
            out.push_str(&line[at..whole.start()]);
            out.push_str(&cap[1]);
            out.push_str(new);
            out.push_str(&cap[3]);
            at = whole.end();
        }
        out.push_str(&line[at..]);
    }
    out
}

/// `text` with file line `line` (from 1) replaced by `f(line)`; the line's
/// ending (`\n`, `\r\n` or none) is kept.
fn replace_line(text: &str, line: usize, f: impl FnOnce(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut f = Some(f);
    for (i, l) in text.split_inclusive('\n').enumerate() {
        if i + 1 == line
            && let Some(f) = f.take()
        {
            let body = l.trim_end_matches(['\n', '\r']);
            out.push_str(&f(body));
            out.push_str(&l[body.len()..]);
        } else {
            out.push_str(l);
        }
    }
    out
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

    fn apply(v: &Vault, plan: &MovePlan) {
        for p in &plan.patches {
            v.apply_patch(p).unwrap();
        }
    }

    #[test]
    fn renaming_a_heading_rewrites_the_links_to_it() {
        let (dir, v, notes) = vault(&[
            ("Dune.md", "# Dune\n## Plot  \r\nText [[#Plot]]\n## Cast\n"),
            (
                "A.md",
                "[[Dune#Plot]] [[Dune#plot|the plot]] [x](Dune.md#Plot) [[Dune#Cast]] `[[Dune#Plot]]`\n",
            ),
            ("B.md", "[[Other#Plot]]\n"),
        ]);
        let plan = v
            .plan_rename_heading(&notes, &NoteId::from("Dune"), "plot", "Story so far")
            .unwrap();
        let paths: Vec<_> = plan.patches.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(paths, ["A.md", "Dune.md"]);
        apply(&v, &plan);
        let read = |p: &str| fs::read_to_string(dir.path().join(p)).unwrap();
        assert_eq!(
            read("A.md"),
            "[[Dune#Story so far]] [[Dune#Story so far|the plot]] [x](Dune.md#Story%20so%20far) [[Dune#Cast]] `[[Dune#Plot]]`\n"
        );
        assert_eq!(
            read("Dune.md"),
            "# Dune\n## Story so far\r\nText [[#Story so far]]\n## Cast\n"
        );
        assert_eq!(read("B.md"), "[[Other#Plot]]\n");
    }

    #[test]
    fn heading_renames_that_would_mislead_are_refused() {
        let (_dir, v, notes) = vault(&[("Dune.md", "## Plot\n## Cast\n")]);
        let id = NoteId::from("Dune");
        for (old, new) in [
            ("Plot", "Cast"),
            ("Plot", "a#b"),
            ("Plot", " "),
            ("Nope", "X"),
        ] {
            assert!(
                v.plan_rename_heading(&notes, &id, old, new).is_err(),
                "{old} -> {new}"
            );
        }
        // A change of case only is a rename.
        let plan = v.plan_rename_heading(&notes, &id, "Plot", "plot").unwrap();
        assert_eq!(plan.patches.len(), 1);
    }
}
