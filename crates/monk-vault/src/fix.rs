//! Fixing links that still use a note's old name after it was renamed or
//! moved. Planning reads only; the result is a list of [`Patch`]es for the
//! user to review and [`Vault::apply_patch`] to write.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::sync::LazyLock;

use monk_core::{Note, NoteId};
use regex::Regex;

use crate::edit::{EditError, Patch};
use crate::parse::{
    INLINE_CODE, MD_LINK, WIKILINK, is_external, md_link, percent_decode, percent_encode_path,
    unescape_pipe,
};
use crate::resolve::{is_attachment, link_key};
use crate::{Resolver, Target, Vault};

/// A note that could not be planned for, and why. Nothing is written to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixSkip {
    /// Vault path of the note.
    pub path: String,
    /// Why it was skipped.
    pub reason: String,
}

/// The link fixes for a vault: patches to review, and notes left alone.
#[derive(Debug, Default)]
pub struct FixPlan {
    /// One patch per note with links to fix.
    pub patches: Vec<Patch>,
    /// Notes that could not be planned for.
    pub skipped: Vec<FixSkip>,
}

impl Vault {
    /// Plan fixes for links that point at nothing today but name a note's
    /// former id or former file name. `renames` is `(former id, current id)`,
    /// as `monk_graph::queries::former_names` returns it; `notes` is a fresh
    /// scan.
    ///
    /// A link is only changed when its old name points to exactly one
    /// renamed note, and only if it is broken now: a link that resolves to
    /// some other note is left alone.
    pub fn plan_link_fixes(
        &self,
        notes: &[Note],
        renames: &[(String, String)],
    ) -> Result<FixPlan, EditError> {
        let resolver = Resolver::new(notes);
        let names = OldNames::new(notes, renames);
        let fix = |target: &str| -> Option<&NoteId> {
            if is_attachment(target) {
                return None;
            }
            match resolver.resolve(target) {
                Target::Missing(_) => names.lookup(target),
                Target::Note(_) => None,
            }
        };
        // How each renamed note is written in a wikilink: its file name when
        // that alone reaches it, else its full id.
        let short = |id: &NoteId| -> String {
            match resolver.resolve(id.basename()) {
                Target::Note(found) if &found == id => id.basename().to_owned(),
                _ => id.as_str().to_owned(),
            }
        };

        let mut plan = FixPlan::default();
        for note in notes {
            if !note.links.iter().any(|l| fix(&l.target).is_some()) {
                continue;
            }
            let path = self.note_path(&note.path)?;
            let text = fs::read_to_string(&path).map_err(|source| EditError::Io {
                path: path.clone(),
                source,
            })?;
            if blake3::hash(text.as_bytes()).to_hex().as_str() != note.hash {
                plan.skipped.push(FixSkip {
                    path: note.path.clone(),
                    reason: "changed since it was scanned; run the command again".into(),
                });
                continue;
            }
            let new_text = rewrite_links(&text, |target, form| {
                let id = fix(target)?;
                match form {
                    Form::Wiki => Some(short(id)),
                    Form::Markdown => Some(format!("{}.md", id.as_str())),
                    Form::Asset => None,
                }
            });
            if new_text != text {
                plan.patches.push(Patch::new(&note.path, &text, new_text));
            }
        }
        Ok(plan)
    }
}

/// Old names (full id and file name, lower-cased) that lead to exactly one
/// current note.
struct OldNames<'a> {
    map: HashMap<String, Option<&'a NoteId>>,
}

impl<'a> OldNames<'a> {
    fn new(notes: &'a [Note], renames: &[(String, String)]) -> Self {
        let ids: HashMap<&str, &NoteId> = notes.iter().map(|n| (n.id.as_str(), &n.id)).collect();
        let mut map: HashMap<String, Option<&NoteId>> = HashMap::new();
        for (former, current) in renames {
            let Some(&id) = ids.get(current.as_str()) else {
                continue; // the renamed note is gone too
            };
            let former = NoteId::from(former.as_str());
            for key in [link_key(former.as_str()), link_key(former.basename())] {
                map.entry(key)
                    .and_modify(|seen| {
                        if *seen != Some(id) {
                            *seen = None; // two notes once had this name
                        }
                    })
                    .or_insert(Some(id));
            }
        }
        OldNames { map }
    }

    fn lookup(&self, target: &str) -> Option<&'a NoteId> {
        self.map.get(&link_key(target)).copied().flatten()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// `[[target]]`: replaced by the bare note name.
    Wiki,
    /// `[text](target.md)`: replaced by a path ending in `.md`, written as
    /// is; [`rewrite_links`] encodes it the way the old link was written
    /// (`%20` for spaces, or as it is inside `<...>`).
    Markdown,
    /// `[text](folder/file.png)` or `![](file.pdf#page=2)`, a Markdown link
    /// to an attachment: the full path with its extension, replaced by a
    /// path encoded like the old one.
    Asset,
}

/// A Markdown link whose path is not a note: `<path>` (group 1) or a bare,
/// percent-encoded path (group 2), either with an optional `#fragment`.
static ASSET_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[[^\]\n]*\]\((?:<([^<>\n]+)>|([^)\s<>]+))\)").expect("valid regex")
});

/// Rewrite link targets in a note's full text, leaving every other byte
/// alone. `new_target(target, form)` returns the replacement, or `None` to
/// keep the link as is. Links are found exactly where the parser finds them:
/// not in fenced or inline code, and only wikilinks inside frontmatter.
pub(crate) fn rewrite_links(
    text: &str,
    mut new_target: impl FnMut(&str, Form) -> Option<String>,
) -> String {
    rewrite_headed_links(text, |name, _, form| {
        new_target(name, form).map(|t| (t, None))
    })
}

/// [`rewrite_links`], where the callback also sees a note link's heading
/// (`Plot` in `[[Dune#Plot]]`, `None` for an attachment) and may replace
/// it: `Some((target, Some(heading)))` writes `target#heading` (an empty
/// heading drops the `#`), `Some((target, None))` keeps the heading.
pub(crate) fn rewrite_headed_links(
    text: &str,
    mut new_target: impl FnMut(&str, Option<&str>, Form) -> Option<(String, Option<String>)>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    let mut in_frontmatter = false;
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let content = line.trim_end_matches(['\n', '\r']);
        if i == 0 && content == "---" {
            in_frontmatter = true;
            out.push_str(line);
            continue;
        }
        if in_frontmatter {
            if content == "---" || content == "..." {
                in_frontmatter = false;
                out.push_str(line);
            } else {
                out.push_str(&rewrite_line(line, false, &mut new_target));
            }
            continue;
        }
        let trimmed = content.trim_start();
        let marker = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m));
        match (fence, marker) {
            (None, Some(m)) => fence = Some(m),
            (Some(open), Some(m)) if open == m => fence = None,
            (None, None) => {
                out.push_str(&rewrite_line(line, true, &mut new_target));
                continue;
            }
            _ => {}
        }
        out.push_str(line);
    }
    out
}

fn rewrite_line(
    line: &str,
    markdown_links: bool,
    new_target: &mut impl FnMut(&str, Option<&str>, Form) -> Option<(String, Option<String>)>,
) -> String {
    let code: Vec<Range<usize>> = INLINE_CODE.find_iter(line).map(|m| m.range()).collect();
    let in_code = |r: &Range<usize>| code.iter().any(|c| r.start < c.end && c.start < r.end);

    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for cap in WIKILINK.captures_iter(line) {
        let whole = cap.get_match();
        let Some(target) = cap.get(2) else { continue };
        // `[[Note\|alias]]` in a table: keep the backslash, change the name.
        let (name, heading) = unescape_pipe(
            target.as_str(),
            cap.get(3).map(|m| m.as_str()),
            cap.get(4).is_some(),
        );
        let name_range = target.start()..target.start() + name.len();
        if in_code(&whole.range()) {
            continue;
        }
        match new_target(name.trim(), heading.map(str::trim), Form::Wiki) {
            Some((new, None)) => edits.push((name_range, new)),
            Some((new, Some(h))) => {
                let end = match (cap.get(3), heading) {
                    (Some(m), Some(written)) => m.start() + written.len(),
                    _ => name_range.end,
                };
                let new = if h.is_empty() {
                    new
                } else {
                    format!("{new}#{h}")
                };
                edits.push((name_range.start..end, new));
            }
            None => {}
        }
    }
    if markdown_links {
        for cap in MD_LINK.captures_iter(line) {
            let whole = cap.get_match();
            let link = md_link(&cap);
            let raw = if link.angle {
                link.target.as_str().to_owned()
            } else {
                percent_decode(link.target.as_str())
            };
            if in_code(&whole.range()) || is_external(&raw) {
                continue;
            }
            let (prefix, rest) = match raw.strip_prefix("./") {
                Some(rest) => ("./", rest),
                None => ("", raw.as_str()),
            };
            let bare = rest.strip_suffix(".md").unwrap_or(rest);
            let heading = link.heading.map(|h| {
                if link.angle {
                    h.as_str().to_owned()
                } else {
                    percent_decode(h.as_str())
                }
            });
            let encode = |s: &str| {
                if link.angle {
                    s.to_owned()
                } else {
                    percent_encode_path(s)
                }
            };
            match new_target(bare, heading.as_deref(), Form::Markdown) {
                Some((new, None)) => {
                    edits.push((link.target.range(), format!("{prefix}{}", encode(&new))));
                }
                Some((new, Some(h))) => {
                    let end = link.heading.map_or(link.target.end(), |m| m.end());
                    let mut text = format!("{prefix}{}", encode(&new));
                    if !h.is_empty() {
                        text = format!("{text}#{}", encode(&h));
                    }
                    edits.push((link.target.start()..end, text));
                }
                None => {}
            }
        }
    }
    if markdown_links {
        for cap in ASSET_LINK.captures_iter(line) {
            let Some((written, angle)) = cap
                .get(1)
                .map(|m| (m, true))
                .or_else(|| cap.get(2).map(|m| (m, false)))
            else {
                continue;
            };
            let path_len = written.as_str().find('#').unwrap_or(written.len());
            let range = written.start()..written.start() + path_len;
            let raw = &line[range.clone()];
            let raw = if angle {
                raw.to_owned()
            } else {
                percent_decode(raw)
            };
            if in_code(&cap.get_match().range()) || is_external(&raw) || !is_attachment(&raw) {
                continue;
            }
            let (prefix, rest) = match raw.strip_prefix("./") {
                Some(rest) => ("./", rest),
                None => ("", raw.as_str()),
            };
            if let Some((new, _)) = new_target(rest, None, Form::Asset) {
                let new = if angle {
                    new
                } else {
                    percent_encode_path(&new)
                };
                edits.push((range, format!("{prefix}{new}")));
            }
        }
    }
    if edits.is_empty() {
        return line.to_owned();
    }

    edits.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(line.len() + 16);
    let mut at = 0;
    for (range, new) in edits {
        if range.start < at {
            continue; // overlapping match; keep the first
        }
        out.push_str(&line[at..range.start]);
        out.push_str(&new);
        at = range.end;
    }
    out.push_str(&line[at..]);
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::parse_note;

    /// Rename every target spelled `Old` (any case) to `New Name`.
    fn rename(text: &str) -> String {
        rewrite_links(text, |t, form| {
            t.eq_ignore_ascii_case("old").then(|| match form {
                Form::Wiki => "New Name".to_owned(),
                Form::Markdown | Form::Asset => "Dir/New.md".to_owned(),
            })
        })
    }

    #[test]
    fn rewrites_every_link_form_and_keeps_the_rest() {
        assert_eq!(
            rename("a [[Old]] b ![[old#Part|shown]] [[Other]] [x](Old.md#h) [y](./old.md)\n"),
            "a [[New Name]] b ![[New Name#Part|shown]] [[Other]] [x](Dir/New.md#h) [y](./Dir/New.md)\n"
        );
        assert_eq!(rename("[[ Old ]]"), "[[New Name]]");
        assert_eq!(rename("| [[Old\\|o]] |"), "| [[New Name\\|o]] |");
        assert_eq!(rename("[m](mailto:Old.md)"), "[m](mailto:Old.md)");
        assert_eq!(
            rename("[u](https://x.org/Old.md)"),
            "[u](https://x.org/Old.md)"
        );
    }

    #[test]
    fn markdown_links_with_spaces_keep_their_style() {
        let to_spaced = |text: &str| {
            rewrite_links(text, |t, form| {
                (t == "Old Note" || t == "Old").then(|| match form {
                    Form::Wiki => "New Note".to_owned(),
                    Form::Markdown | Form::Asset => "Dir/New Note.md".to_owned(),
                })
            })
        };
        assert_eq!(
            to_spaced("[a](Old%20Note.md#My%20Part) [b](<Old Note.md#My Part>) [c](Old.md)"),
            "[a](Dir/New%20Note.md#My%20Part) [b](<Dir/New Note.md#My Part>) [c](Dir/New%20Note.md)"
        );
    }

    #[test]
    fn markdown_links_to_attachments() {
        let moved = |text: &str| {
            rewrite_links(text, |t, form| {
                (form == Form::Asset && t.eq_ignore_ascii_case("img/a b.png"))
                    .then(|| "Assets/a b.png".to_owned())
            })
        };
        assert_eq!(
            moved(
                "![](img/a%20b.png) [p](<./img/a b.png>) ![x](img/a%20b.png#c) [n](img/a%20b.md)"
            ),
            "![](Assets/a%20b.png) [p](<./Assets/a b.png>) ![x](Assets/a%20b.png#c) [n](img/a%20b.md)"
        );
        assert_eq!(
            moved("`![](img/a%20b.png)` [w](https://x.org/img/a%20b.png)"),
            "`![](img/a%20b.png)` [w](https://x.org/img/a%20b.png)"
        );
    }

    #[test]
    fn leaves_code_alone_and_keeps_line_endings() {
        let text =
            "[[Old]]\r\n`[[Old]]` [[Old]]\r\n```\n[[Old]]\n```\n~~~md\n[[Old]]\n~~~\nend [[Old]]";
        assert_eq!(
            rename(text),
            "[[New Name]]\r\n`[[Old]]` [[New Name]]\r\n```\n[[Old]]\n```\n~~~md\n[[Old]]\n~~~\nend [[New Name]]"
        );
    }

    #[test]
    fn frontmatter_wikilinks_only() {
        let text = "---\nrelated: \"[[Old]]\"\nsee: \"[a](Old.md)\"\n---\n[a](Old.md)\n";
        assert_eq!(
            rename(text),
            "---\nrelated: \"[[New Name]]\"\nsee: \"[a](Old.md)\"\n---\n[a](Dir/New.md)\n"
        );
        // A `---` later in the body is a rule, not frontmatter.
        assert_eq!(
            rename("x\n---\n[[Old]]\n---\n"),
            "x\n---\n[[New Name]]\n---\n"
        );
    }

    #[test]
    fn plans_only_broken_links_with_one_owner() {
        let dir = tempfile::tempdir().unwrap();
        let files = [
            ("Archive/Monk.md", "# Monk"),
            ("Ideas.md", "x"),
            (
                "Index.md",
                "[[Projects/Monk]] [[Monk]] [[Projects/Monk#Plan|plan]] [m](Projects/Monk.md)\n\
                 [[Old Ideas]] [[Gone]] [[Twice]]\n`[[Projects/Monk]]`\n",
            ),
            ("A.md", "a"),
            ("B.md", "b"),
            ("Clean.md", "[[Ideas]]"),
        ];
        for (path, text) in files {
            let p = dir.path().join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        let notes = vault.scan().unwrap().notes;
        let renames = [
            ("Projects/Monk".to_owned(), "Archive/Monk".to_owned()),
            ("Old Ideas".to_owned(), "Ideas".to_owned()),
            ("Gone".to_owned(), "Deleted".to_owned()), // current note no longer exists
            ("Twice".to_owned(), "A".to_owned()),      // two notes were once `Twice`
            ("Twice".to_owned(), "B".to_owned()),
        ];

        let plan = vault.plan_link_fixes(&notes, &renames).unwrap();
        assert!(plan.skipped.is_empty());
        assert_eq!(plan.patches.len(), 1, "only Index.md has broken old links");
        let p = &plan.patches[0];
        assert_eq!(p.path, "Index.md");
        assert_eq!(
            p.new_text,
            "[[Monk]] [[Monk]] [[Monk#Plan|plan]] [m](Archive/Monk.md)\n\
             [[Ideas]] [[Gone]] [[Twice]]\n`[[Projects/Monk]]`\n"
        );
        assert_eq!(p.hunks.len(), 1);

        // Once written, the fixed links resolve and nothing is left to plan.
        vault.apply_patch(p).unwrap();
        let notes = vault.scan().unwrap().notes;
        assert!(
            vault
                .plan_link_fixes(&notes, &renames)
                .unwrap()
                .patches
                .is_empty()
        );
    }

    #[test]
    fn uses_the_full_id_when_the_file_name_is_ambiguous() {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in [
            ("Monk.md", "root"),
            ("Archive/Monk.md", "moved"),
            ("Index.md", "[[Projects/Monk]]"),
        ] {
            let p = dir.path().join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        let notes = vault.scan().unwrap().notes;
        let plan = vault
            .plan_link_fixes(&notes, &[("Projects/Monk".into(), "Archive/Monk".into())])
            .unwrap();
        assert_eq!(plan.patches[0].new_text, "[[Archive/Monk]]");
        let fixed = parse_note(Path::new("Index.md"), &plan.patches[0].new_text);
        assert_eq!(fixed.links[0].target, "Archive/Monk");
    }

    #[test]
    fn skips_a_note_edited_after_the_scan() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("New.md"), "").unwrap();
        fs::write(dir.path().join("Index.md"), "[[Old]]").unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let notes = vault.scan().unwrap().notes;
        fs::write(dir.path().join("Index.md"), "[[Old]] edited").unwrap();
        let plan = vault
            .plan_link_fixes(&notes, &[("Old".into(), "New".into())])
            .unwrap();
        assert!(plan.patches.is_empty());
        assert_eq!(plan.skipped[0].path, "Index.md");
    }
}
