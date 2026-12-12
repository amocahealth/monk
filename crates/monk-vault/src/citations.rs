//! Checking the sources a text cites (docs/adr/0031): every
//! `[[Note]]`, `[[Note#Heading]]`, `[[Note#^block]]` and Pandoc `[@key]`
//! in an agent's answer or a report, resolved against the vault the way
//! links are. A citation that leads nowhere is reported, never dropped, so
//! a report that names a source names one that exists.

use std::collections::BTreeMap;

use monk_core::Note;

use crate::parse::{WIKILINK, strip_code};
use crate::resolve::{Resolver, Target, is_attachment};

/// A source a text cites, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cited {
    /// The note's vault path.
    pub path: String,
    /// Its title.
    pub title: String,
    /// The headings and blocks cited in it (`Goals`, `^abc`), in order.
    pub anchors: Vec<String>,
    /// How often it is cited.
    pub count: usize,
    /// The file line (from 1) of the first heading or block cited in it,
    /// for opening the note there; `None` when only the note is cited.
    pub line: Option<usize>,
}

/// A citation that does not resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    /// The citation as written: `[[Ghost]]`, `[[Note#Nope]]`, `[@key]`.
    pub text: String,
    /// Why it does not resolve.
    pub why: String,
}

/// What [`check`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CitationCheck {
    /// The notes cited, first cited first.
    pub sources: Vec<Cited>,
    /// Citations that lead nowhere.
    pub broken: Vec<Broken>,
}

impl CitationCheck {
    /// Whether every citation resolves.
    pub fn ok(&self) -> bool {
        self.broken.is_empty()
    }
}

/// A heading as a link names it: case, spacing and `#` marks aside.
fn heading_key(s: &str) -> String {
    s.trim()
        .trim_matches('#')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The headings of a note's body (code left out).
pub fn headings(note: &Note) -> Vec<String> {
    heading_lines(note).into_iter().map(|(h, _)| h).collect()
}

/// The headings of a note's body with their file lines (from 1).
fn heading_lines(note: &Note) -> Vec<(String, usize)> {
    strip_code(&note.body)
        .lines()
        .enumerate()
        .filter_map(|(i, l)| {
            let t = l.trim_start();
            let hashes = t.chars().take_while(|c| *c == '#').count();
            if (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t']) {
                let text = t[hashes..].trim().trim_end_matches('#').trim().to_owned();
                Some((text, note.body_line + i))
            } else {
                None
            }
        })
        .collect()
}

/// Resolve every citation in `text` (code blocks, inline code and
/// `%%comments%%` left out) against `notes`.
pub fn check(text: &str, notes: &[Note]) -> CitationCheck {
    let resolver = Resolver::new(notes);
    let by_id: BTreeMap<&str, &Note> = notes.iter().map(|n| (n.id.as_str(), n)).collect();
    let plain = strip_code(text);
    let mut out = CitationCheck::default();
    let mut seen_broken: Vec<String> = Vec::new();
    let cite = |note: &Note, anchor: Option<(String, usize)>, out: &mut CitationCheck| {
        let at = match out.sources.iter().position(|c| c.path == note.path) {
            Some(i) => i,
            None => {
                out.sources.push(Cited {
                    path: note.path.clone(),
                    title: note.title.clone(),
                    anchors: Vec::new(),
                    count: 0,
                    line: None,
                });
                out.sources.len() - 1
            }
        };
        let c = &mut out.sources[at];
        c.count += 1;
        if let Some((a, line)) = anchor
            && !c.anchors.contains(&a)
        {
            c.anchors.push(a);
            c.line.get_or_insert(line);
        }
    };
    let mut broken = |text: String, why: String, out: &mut CitationCheck| {
        if !seen_broken.contains(&text) {
            seen_broken.push(text.clone());
            out.broken.push(Broken { text, why });
        }
    };

    for cap in WIKILINK.captures_iter(&plain) {
        let whole = cap.get(0).map_or("", |m| m.as_str()).to_owned();
        let target = cap.get(2).map_or("", |m| m.as_str()).trim();
        if is_attachment(target) {
            continue;
        }
        let anchor = cap
            .get(3)
            .map(|m| m.as_str().trim().to_owned())
            .filter(|a| !a.is_empty());
        let note = match resolver.resolve(target) {
            Target::Note(id) => by_id.get(id.as_str()).copied(),
            Target::Missing(_) => None,
        };
        let Some(note) = note else {
            broken(whole, format!("no note named {target:?}"), &mut out);
            continue;
        };
        match anchor {
            None => cite(note, None, &mut out),
            Some(a) if a.starts_with('^') => {
                let id = &a[1..];
                if let Some(b) = note.blocks.iter().find(|b| b.id == id) {
                    cite(note, Some((a.clone(), b.line)), &mut out);
                } else {
                    broken(
                        whole,
                        format!("{} has no block ^{id}", note.title),
                        &mut out,
                    );
                }
            }
            Some(a) => {
                // `Note#A#B` names B under A; B is what must exist.
                let last = a.rsplit('#').next().unwrap_or(&a);
                let want = heading_key(last);
                if let Some((_, line)) = heading_lines(note)
                    .into_iter()
                    .find(|(h, _)| heading_key(h) == want)
                {
                    cite(note, Some((last.trim().to_owned(), line)), &mut out);
                } else {
                    broken(
                        whole,
                        format!("{} has no heading {:?}", note.title, last.trim()),
                        &mut out,
                    );
                }
            }
        }
    }
    for c in crate::cite::citations(&plain) {
        let text = format!("[@{}]", c.key);
        match resolver.resolve(&format!("@{}", c.key)) {
            Target::Note(id) => match by_id.get(id.as_str()) {
                Some(note) => cite(note, None, &mut out),
                None => broken(text, format!("no source with citekey {}", c.key), &mut out),
            },
            Target::Missing(_) => {
                broken(text, format!("no source with citekey {}", c.key), &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_note;
    use std::path::Path;

    fn notes() -> Vec<Note> {
        vec![
            parse_note(
                Path::new("Projects/Monk.md"),
                "# Monk\n\n## Goals\n\nShip it. ^ship\n\n```\n## Not a heading\n```\n",
            ),
            parse_note(
                Path::new("Sources/Walker.md"),
                "---\ncitekey: walker2017\n---\n# Why we sleep\n",
            ),
        ]
    }

    #[test]
    fn good_citations_become_sources() {
        let text = "Monk ships [[Projects/Monk#Goals]] soon [[Monk#^ship]], says [[Monk]].\n\
                    Sleep matters [see @walker2017, p. 4].";
        let c = check(text, &notes());
        assert!(c.ok(), "{:?}", c.broken);
        assert_eq!(c.sources.len(), 2);
        assert_eq!(c.sources[0].path, "Projects/Monk.md");
        assert_eq!(c.sources[0].anchors, ["Goals", "^ship"]);
        assert_eq!(c.sources[0].count, 3);
        // The first anchor cited: `## Goals` is line 3 of the file.
        assert_eq!(c.sources[0].line, Some(3));
        assert_eq!(c.sources[1].title, "Why we sleep");
        assert_eq!(c.sources[1].line, None);
        // A block, in a note with frontmatter: lines count from the file's top.
        let c = check("[[Monk#^ship]]", &notes());
        assert_eq!(c.sources[0].line, Some(5));
        let fm = vec![parse_note(
            Path::new("A.md"),
            "---\ntitle: A\n---\nText\n\n## Deep\n",
        )];
        assert_eq!(check("[[A#deep]]", &fm).sources[0].line, Some(6));
    }

    #[test]
    fn broken_citations_are_reported_once() {
        let text = "[[Ghost]] and [[Ghost]], [[Monk#Plans]], [[Monk#Not a heading]], \
                    [[Monk#^nope]], [@nobody2020]. `[[Code]]` is not a citation, \
                    nor ![[pic.png]].\n\n```base\nfilters: '[[Also code]]'\n```\n";
        let c = check(text, &notes());
        let texts: Vec<_> = c.broken.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "[[Ghost]]",
                "[[Monk#Plans]]",
                "[[Monk#Not a heading]]",
                "[[Monk#^nope]]",
                "[@nobody2020]"
            ]
        );
        assert!(c.broken[1].why.contains("no heading \"Plans\""));
        assert!(c.sources.is_empty());
    }

    #[test]
    fn heading_matching_ignores_case_and_spacing() {
        let c = check("[[Monk#goals]] [[Monk#Monk#Goals]]", &notes());
        assert!(c.ok(), "{:?}", c.broken);
    }
}
