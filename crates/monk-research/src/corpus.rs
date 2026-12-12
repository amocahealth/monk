//! The vault as the research views read it: notes outside the templates
//! folder, each relation between them resolved once.
//!
//! A relation comes from a link in a property whose type definition names
//! one (`supports = { type = "link", relation = "SUPPORTS" }`), else from
//! the property's name as the research pack spells it (`supports`,
//! `opposes`, `sources`, …), and from Pandoc citations (`[@key]` cites).
//! The same links become typed edges in the harness graph (docs/adr/0030).

use std::collections::HashMap;

use monk_core::{LinkKind, Note};
use monk_vault::{Relation, Resolver, Schema, Target};
use serde_json::Value;

/// One relation between two notes, as written in the first.
#[derive(Debug, Clone)]
pub struct Edge {
    /// Index of the note it is written in, in [`Corpus::notes`].
    pub from: usize,
    /// Index of the note it reaches, if any (and not in the templates folder).
    pub to: Option<usize>,
    /// The target as written: a title, or `@key` for a citation.
    pub target: String,
    /// What it means.
    pub relation: Relation,
    /// The property it is in; `None` for a citation in the text.
    pub via: Option<String>,
    /// A citation's locator (`p. 4`).
    pub locator: Option<String>,
}

/// The research view of a vault.
pub struct Corpus<'a> {
    /// The notes, templates folder left out, in vault order.
    pub notes: Vec<&'a Note>,
    /// Every relation, in note order.
    pub edges: Vec<Edge>,
    by_path: HashMap<&'a str, usize>,
    /// Edge indices by target note.
    incoming: HashMap<usize, Vec<usize>>,
    /// Edge indices by source note.
    outgoing: HashMap<usize, Vec<usize>>,
}

/// The relation a property name stands for in the research pack, for a
/// vault whose type definitions do not say.
pub fn default_relation(property: &str) -> Option<Relation> {
    Some(match property.to_ascii_lowercase().as_str() {
        "supports" => Relation::Supports,
        "opposes" | "refutes" | "contradicts" => Relation::Opposes,
        "answers" | "tests" => Relation::Answers,
        "cites" | "sources" | "source" | "references" => Relation::Cites,
        "uses" | "protocols" | "datasets" | "methods" => Relation::Uses,
        "produced" => Relation::Produced,
        "derived_from" | "derived-from" | "derivedfrom" => Relation::DerivedFrom,
        "same_as" | "same-as" | "sameas" => Relation::SameAs,
        "fields" | "field" | "parent" => Relation::InField,
        _ => return None,
    })
}

impl<'a> Corpus<'a> {
    /// The corpus of `notes`, leaving out those under `templates` (a vault
    /// folder; `None` or empty: none). `schema` gives the relations type
    /// definitions declare.
    pub fn new(notes: &'a [Note], templates: Option<&str>, schema: Option<&Schema>) -> Self {
        let templates = templates
            .map(|t| t.trim_matches('/'))
            .filter(|t| !t.is_empty())
            .map(|t| format!("{t}/"));
        let kept: Vec<&'a Note> = notes
            .iter()
            .filter(|n| templates.as_deref().is_none_or(|t| !n.path.starts_with(t)))
            .collect();
        let by_path: HashMap<&'a str, usize> = kept
            .iter()
            .enumerate()
            .map(|(i, n)| (n.path.as_str(), i))
            .collect();
        let by_id: HashMap<&str, usize> = kept
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let resolver = Resolver::new(notes);
        let mut declared: HashMap<(String, String), Relation> = HashMap::new();
        if let Some(schema) = schema {
            for def in &schema.types {
                for p in &def.properties {
                    if let Some(r) = p.relation {
                        declared.insert(
                            (def.name.to_ascii_lowercase(), p.name.to_ascii_lowercase()),
                            r,
                        );
                    }
                }
            }
        }
        let mut edges = Vec::new();
        for (from, note) in kept.iter().enumerate() {
            let ty = note.note_type.as_deref().unwrap_or("").to_ascii_lowercase();
            for l in &note.links {
                let relation = match (&l.via, l.kind) {
                    (None, LinkKind::Cite) => Relation::Cites,
                    (Some(via), _) => {
                        match declared
                            .get(&(ty.clone(), via.to_ascii_lowercase()))
                            .copied()
                            .or_else(|| default_relation(via))
                        {
                            Some(r) => r,
                            None => continue,
                        }
                    }
                    (None, _) => continue,
                };
                let to = match resolver.resolve(&l.target) {
                    Target::Note(id) => by_id.get(id.as_str()).copied(),
                    Target::Missing(_) => None,
                };
                // A note relating to itself says nothing.
                if to == Some(from) {
                    continue;
                }
                edges.push(Edge {
                    from,
                    to,
                    target: l.target.clone(),
                    relation,
                    via: l.via.clone(),
                    locator: if l.kind == LinkKind::Cite {
                        l.alias.clone()
                    } else {
                        None
                    },
                });
            }
        }
        let mut incoming: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut outgoing: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, e) in edges.iter().enumerate() {
            outgoing.entry(e.from).or_default().push(i);
            if let Some(t) = e.to {
                incoming.entry(t).or_default().push(i);
            }
        }
        Corpus {
            notes: kept,
            edges,
            by_path,
            incoming,
            outgoing,
        }
    }

    /// The index of the note at vault path `path`.
    pub fn index_of(&self, path: &str) -> Option<usize> {
        self.by_path.get(path).copied()
    }

    /// Indices of the notes of type `ty` (case ignored), in vault order.
    pub fn of_type(&self, ty: &str) -> Vec<usize> {
        (0..self.notes.len())
            .filter(|i| is_type(self.notes[*i], ty))
            .collect()
    }

    /// Relations written in note `i`.
    pub fn out(&self, i: usize) -> impl Iterator<Item = &Edge> {
        self.outgoing
            .get(&i)
            .into_iter()
            .flatten()
            .map(|e| &self.edges[*e])
    }

    /// Relations that reach note `i`.
    pub fn into(&self, i: usize) -> impl Iterator<Item = &Edge> {
        self.incoming
            .get(&i)
            .into_iter()
            .flatten()
            .map(|e| &self.edges[*e])
    }

    /// The notes `i` reaches by `relation`, each once, in order.
    pub fn targets(&self, i: usize, relation: Relation) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for e in self.out(i).filter(|e| e.relation == relation) {
            if let Some(t) = e.to
                && !out.contains(&t)
            {
                out.push(t);
            }
        }
        out
    }

    /// The notes that reach `i` by `relation`, each once, in order.
    pub fn sources(&self, i: usize, relation: Relation) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for e in self.into(i).filter(|e| e.relation == relation) {
            if !out.contains(&e.from) {
                out.push(e.from);
            }
        }
        out
    }

    /// Text property `key` of note `i`, trimmed; numbers as text.
    pub fn text(&self, i: usize, key: &str) -> Option<String> {
        prop_text(self.notes[i], key)
    }
}

/// Whether `note` has type `ty`, case ignored.
pub fn is_type(note: &Note, ty: &str) -> bool {
    note.note_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case(ty))
}

/// Text property `key` of `note`, trimmed, empty as `None`; numbers and
/// booleans as text; the first item of a list.
pub fn prop_text(note: &Note, key: &str) -> Option<String> {
    let v = note
        .frontmatter
        .as_object()?
        .iter()
        .find_map(|(k, v)| k.eq_ignore_ascii_case(key).then_some(v))?;
    match v {
        Value::String(s) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(items) => items
            .first()
            .and_then(Value::as_str)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;

    /// Parse `(path, text)` pairs into notes.
    pub(crate) fn notes(files: &[(&str, &str)]) -> Vec<Note> {
        files
            .iter()
            .map(|(p, t)| monk_vault::parse_note(Path::new(p), t))
            .collect()
    }

    #[test]
    fn relations_from_properties_and_citations() {
        let notes = notes(&[
            (
                "Evidence/E1.md",
                "---\ntype: Evidence\nsupports: [\"[[C1]]\"]\nsources: [\"[[S1]]\"]\n---\n# E1\nAs [@walker2017, p. 3] and [@nobody] say.\n",
            ),
            ("Claims/C1.md", "---\ntype: Claim\n---\n# C1\n"),
            (
                "Sources/S1.md",
                "---\ntype: Source\ncitekey: walker2017\n---\n# S1\n",
            ),
            (
                "Templates/Research/Evidence.md",
                "---\ntype: Evidence\nsupports: [\"[[C1]]\"]\n---\n# {{title}}\n",
            ),
        ]);
        let c = Corpus::new(&notes, Some("Templates"), None);
        assert_eq!(c.notes.len(), 3, "the template is left out");
        let e1 = c.index_of("Evidence/E1.md").unwrap();
        let c1 = c.index_of("Claims/C1.md").unwrap();
        let s1 = c.index_of("Sources/S1.md").unwrap();
        assert_eq!(c.targets(e1, Relation::Supports), [c1]);
        assert_eq!(c.targets(e1, Relation::Cites), [s1]);
        assert_eq!(c.sources(c1, Relation::Supports), [e1]);
        let cites: Vec<_> = c
            .out(e1)
            .filter(|e| e.via.is_none())
            .map(|e| (e.target.as_str(), e.to.is_some(), e.locator.as_deref()))
            .collect();
        assert_eq!(
            cites,
            [
                ("@walker2017", true, Some("p. 3")),
                ("@nobody", false, None)
            ]
        );
        assert_eq!(c.of_type("evidence"), [e1]);
    }
}
