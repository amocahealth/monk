//! The library: every `Source` note with what the research views need
//! (authors, year, identifiers, reading status), who cites it and what it
//! cites, and the library's health: citations no note answers, works
//! written down twice, sources without a citekey.

use std::collections::BTreeMap;

use monk_core::ident::IdKind;
use monk_vault::Relation;

use crate::corpus::{Corpus, is_type, prop_text};
use crate::reference::Reference;

/// A note that cites a source.
#[derive(Debug, Clone, PartialEq)]
pub struct Citing {
    /// Its vault path.
    pub path: String,
    /// Its title.
    pub title: String,
    /// Its type, if any.
    pub note_type: Option<String>,
    /// How: the property (`sources`, `cites`), or `None` for `[@key]` text.
    pub via: Option<String>,
    /// A citation's locator (`p. 4`).
    pub locator: Option<String>,
    /// The line of the note that cites it, for `[@key]` citations.
    pub line: Option<String>,
}

/// A `Source` note, as the library lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// Vault path.
    pub path: String,
    /// Title.
    pub title: String,
    /// The record its properties make.
    pub reference: Reference,
    /// `to-read`, `reading`, `read`, or what the note says; empty if unset.
    pub status: String,
    /// Titles of the fields it is in.
    pub fields: Vec<String>,
    /// Paths of the notes it cites.
    pub cites: Vec<String>,
    /// The notes that cite it.
    pub cited_by: Vec<Citing>,
    /// Claims, evidence and other research notes that name it as a source.
    pub used_by: usize,
    /// Last change, milliseconds since the epoch, when known.
    pub mtime: Option<i64>,
}

impl Source {
    /// The citekey, if it has one.
    pub fn citekey(&self) -> Option<&str> {
        self.reference.citekey.as_deref()
    }
}

/// A citation `[@key]` whose key no note has.
#[derive(Debug, Clone, PartialEq)]
pub struct Unresolved {
    /// The key, without `@`.
    pub key: String,
    /// `(path, title)` of the notes that cite it.
    pub notes: Vec<(String, String)>,
}

/// Notes that hold the same identifier: probably one work written twice.
#[derive(Debug, Clone, PartialEq)]
pub struct Duplicate {
    /// What kind of identifier.
    pub kind: IdKind,
    /// The identifier, normalised.
    pub id: String,
    /// The notes' paths.
    pub paths: Vec<String>,
}

/// The library and its health.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    /// Sources, in vault order.
    pub sources: Vec<Source>,
    /// Citations that reach no note, by key.
    pub unresolved: Vec<Unresolved>,
    /// Identifiers held by more than one source.
    pub duplicates: Vec<Duplicate>,
    /// Paths of sources without a citekey (Pandoc cannot cite them).
    pub missing_citekey: Vec<String>,
}

impl Library {
    /// The source at `path`.
    pub fn get(&self, path: &str) -> Option<&Source> {
        self.sources.iter().find(|s| s.path == path)
    }

    /// The distinct values of the sources' `kind` and `status`, sorted.
    pub fn facets(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let mut kinds: Vec<String> = Vec::new();
        let mut statuses: Vec<String> = Vec::new();
        let mut fields: Vec<String> = Vec::new();
        for s in &self.sources {
            push_unique(&mut kinds, &s.reference.kind);
            push_unique(&mut statuses, &s.status);
            for f in &s.fields {
                push_unique(&mut fields, f);
            }
        }
        for v in [&mut kinds, &mut statuses, &mut fields] {
            v.retain(|x| !x.is_empty());
            v.sort();
        }
        (kinds, statuses, fields)
    }
}

fn push_unique(v: &mut Vec<String>, s: &str) {
    if !v.iter().any(|x| x == s) {
        v.push(s.to_owned());
    }
}

/// The library of `corpus`.
pub fn library(corpus: &Corpus<'_>) -> Library {
    let mut lib = Library::default();
    for i in corpus.of_type("Source") {
        let note = corpus.notes[i];
        let reference = Reference::from_note(note);
        let mut cited_by = Vec::new();
        let mut used_by = 0;
        let mut seen: Vec<usize> = Vec::new();
        for e in corpus.into(i).filter(|e| e.relation == Relation::Cites) {
            let from = corpus.notes[e.from];
            if !seen.contains(&e.from) {
                seen.push(e.from);
                if from.note_type.is_some() && !is_type(from, "Source") {
                    used_by += 1;
                }
            }
            let line = match &e.via {
                None => from
                    .body
                    .lines()
                    .find(|l| l.contains(&e.target))
                    .map(|l| clip(l.trim(), 200)),
                Some(_) => None,
            };
            cited_by.push(Citing {
                path: from.path.clone(),
                title: from.title.clone(),
                note_type: from.note_type.clone(),
                via: e.via.clone(),
                locator: e.locator.clone(),
                line,
            });
        }
        let cites = corpus
            .targets(i, Relation::Cites)
            .into_iter()
            .map(|t| corpus.notes[t].path.clone())
            .collect();
        let fields = corpus
            .targets(i, Relation::InField)
            .into_iter()
            .map(|t| corpus.notes[t].title.clone())
            .collect();
        if reference.citekey.is_none() {
            lib.missing_citekey.push(note.path.clone());
        }
        lib.sources.push(Source {
            path: note.path.clone(),
            title: note.title.clone(),
            status: prop_text(note, "status").unwrap_or_default(),
            reference,
            fields,
            cites,
            cited_by,
            used_by,
            mtime: note.mtime,
        });
    }

    let mut unresolved: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for e in corpus
        .edges
        .iter()
        .filter(|e| e.to.is_none() && e.via.is_none() && e.target.starts_with('@'))
    {
        let n = corpus.notes[e.from];
        let list = unresolved.entry(e.target[1..].to_owned()).or_default();
        if !list.iter().any(|(p, _)| p == &n.path) {
            list.push((n.path.clone(), n.title.clone()));
        }
    }
    lib.unresolved = unresolved
        .into_iter()
        .map(|(key, notes)| Unresolved { key, notes })
        .collect();

    let mut by_id: BTreeMap<(IdKind, String), Vec<String>> = BTreeMap::new();
    for s in &lib.sources {
        for (k, id) in &s.reference.ids {
            by_id
                .entry((*k, id.clone()))
                .or_default()
                .push(s.path.clone());
        }
    }
    lib.duplicates = by_id
        .into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .map(|((kind, id), paths)| Duplicate { kind, id, paths })
        .collect();
    lib
}

fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

/// How the library is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    /// By title.
    Title,
    /// First author's surname.
    Author,
    /// Newest first.
    #[default]
    Year,
    /// Most cited in the vault first.
    CitedBy,
    /// Most recently changed first.
    Changed,
}

impl SortBy {
    /// Every order, with its label.
    pub const ALL: [(SortBy, &'static str); 5] = [
        (SortBy::Year, "Year"),
        (SortBy::Title, "Title"),
        (SortBy::Author, "Author"),
        (SortBy::CitedBy, "Cited by"),
        (SortBy::Changed, "Changed"),
    ];
}

/// Which sources the library shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    /// Words that must all appear in the title, authors, venue, citekey or
    /// an identifier (case ignored).
    pub text: String,
    /// Only this `kind` (empty: any).
    pub kind: String,
    /// Only this `status` (empty: any; `none`: sources without one).
    pub status: String,
    /// Only sources in this field (empty: any).
    pub field: String,
    /// Published in or after this year.
    pub year_from: Option<i32>,
    /// Published in or before this year.
    pub year_to: Option<i32>,
    /// Only sources with neither a DOI, an arXiv id, a PubMed id nor an ISBN.
    pub missing_ids: bool,
    /// Only sources nothing in the vault cites.
    pub uncited: bool,
    /// The order.
    pub sort: SortBy,
    /// Reverse the order.
    pub reverse: bool,
}

impl Filter {
    /// The sources of `lib` this filter keeps, in its order.
    pub fn apply<'l>(&self, lib: &'l Library) -> Vec<&'l Source> {
        let words: Vec<String> = self
            .text
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let mut out: Vec<&Source> = lib
            .sources
            .iter()
            .filter(|s| {
                let r = &s.reference;
                if !self.kind.is_empty() && !r.kind.eq_ignore_ascii_case(&self.kind) {
                    return false;
                }
                match self.status.as_str() {
                    "" => {}
                    "none" if !s.status.is_empty() => return false,
                    "none" => {}
                    st if !s.status.eq_ignore_ascii_case(st) => return false,
                    _ => {}
                }
                if !self.field.is_empty() && !s.fields.iter().any(|f| f == &self.field) {
                    return false;
                }
                if self
                    .year_from
                    .is_some_and(|y| r.year.is_none_or(|ry| ry < y))
                    || self.year_to.is_some_and(|y| r.year.is_none_or(|ry| ry > y))
                {
                    return false;
                }
                if self.missing_ids
                    && r.ids.iter().any(|(k, _)| {
                        matches!(k, IdKind::Doi | IdKind::Arxiv | IdKind::Pmid | IdKind::Isbn)
                    })
                {
                    return false;
                }
                if self.uncited && !s.cited_by.is_empty() {
                    return false;
                }
                if words.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {} {} {} {}",
                    s.title,
                    r.authors
                        .iter()
                        .map(|a| a.display())
                        .collect::<Vec<_>>()
                        .join(" "),
                    r.venue.as_deref().unwrap_or(""),
                    r.citekey.as_deref().unwrap_or(""),
                    r.ids
                        .iter()
                        .map(|(_, v)| v.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                )
                .to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .collect();
        let surname = |s: &Source| {
            s.reference
                .authors
                .first()
                .map(|a| a.surname().to_lowercase())
                .unwrap_or_default()
        };
        match self.sort {
            SortBy::Title => out.sort_by_key(|s| s.title.to_lowercase()),
            SortBy::Author => out.sort_by_key(|s| (surname(s), s.reference.year)),
            SortBy::Year => {
                out.sort_by_key(|s| (std::cmp::Reverse(s.reference.year), s.title.to_lowercase()))
            }
            SortBy::CitedBy => {
                out.sort_by_key(|s| (std::cmp::Reverse(s.cited_by.len()), s.title.to_lowercase()))
            }
            SortBy::Changed => out.sort_by_key(|s| std::cmp::Reverse(s.mtime)),
        }
        if self.reverse {
            out.reverse();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::tests::notes;

    fn vault() -> Vec<monk_core::Note> {
        notes(&[
            (
                "Sources/Walker 2017.md",
                "---\ntype: Source\nkind: book\nyear: 2017\ncitekey: walker2017\ndoi: 10.1/A\nstatus: read\nauthors: [\"[[Matthew Walker]]\"]\nfields: [\"[[Neuroscience]]\"]\n---\n# Why We Sleep\n",
            ),
            (
                "Sources/Copy.md",
                "---\ntype: Source\nkind: paper\nyear: 2001\ndoi: https://doi.org/10.1/a\n---\n# A copy\n",
            ),
            (
                "Sources/Other.md",
                "---\ntype: Source\nkind: paper\nyear: 2010\ncitekey: other2010\ncites: [\"[[Walker 2017]]\"]\n---\n# Other\n",
            ),
            (
                "Claims/C.md",
                "---\ntype: Claim\nsources: [\"[[Walker 2017]]\"]\n---\n# C\nSleep matters [@walker2017, p. 12] but [@ghost2020].\n",
            ),
            (
                "Fields/Neuroscience.md",
                "---\ntype: Field\n---\n# Neuroscience\n",
            ),
        ])
    }

    #[test]
    fn sources_citations_and_health() {
        let notes = vault();
        let c = Corpus::new(&notes, Some("Templates"), None);
        let lib = library(&c);
        assert_eq!(lib.sources.len(), 3);
        let w = lib.get("Sources/Walker 2017.md").unwrap();
        assert_eq!(w.reference.short(), "Walker 2017");
        assert_eq!(w.fields, ["Neuroscience"]);
        assert_eq!(w.status, "read");
        let how: Vec<_> = w
            .cited_by
            .iter()
            .map(|c| (c.title.as_str(), c.via.as_deref(), c.locator.as_deref()))
            .collect();
        assert_eq!(
            how,
            [
                ("Other", Some("cites"), None),
                ("C", None, Some("p. 12")),
                ("C", Some("sources"), None),
            ]
        );
        assert_eq!(w.used_by, 1, "the claim, not the other source");
        assert!(
            w.cited_by[1]
                .line
                .as_deref()
                .unwrap()
                .contains("Sleep matters")
        );
        assert_eq!(
            lib.get("Sources/Other.md").unwrap().cites,
            ["Sources/Walker 2017.md"]
        );
        assert_eq!(lib.unresolved.len(), 1);
        assert_eq!(lib.unresolved[0].key, "ghost2020");
        assert_eq!(lib.duplicates.len(), 1);
        assert_eq!(lib.duplicates[0].id, "10.1/a");
        assert_eq!(lib.missing_citekey, ["Sources/Copy.md"]);
    }

    #[test]
    fn filters_and_orders() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let lib = library(&c);
        let titles =
            |f: &Filter| -> Vec<String> { f.apply(&lib).iter().map(|s| s.title.clone()).collect() };
        assert_eq!(
            titles(&Filter::default()),
            ["Why We Sleep", "Other", "A copy"]
        );
        assert_eq!(
            titles(&Filter {
                kind: "paper".into(),
                year_from: Some(2005),
                ..Filter::default()
            }),
            ["Other"]
        );
        assert_eq!(
            titles(&Filter {
                text: "walker 10.1/a".into(),
                ..Filter::default()
            }),
            ["Why We Sleep"]
        );
        assert_eq!(
            titles(&Filter {
                status: "none".into(),
                sort: SortBy::Title,
                ..Filter::default()
            }),
            ["A copy", "Other"]
        );
        assert_eq!(
            titles(&Filter {
                missing_ids: true,
                ..Filter::default()
            }),
            ["Other"]
        );
        assert_eq!(
            titles(&Filter {
                sort: SortBy::CitedBy,
                ..Filter::default()
            })[0],
            "Why We Sleep"
        );
        assert_eq!(lib.facets().0, ["book", "paper"]);
    }
}
