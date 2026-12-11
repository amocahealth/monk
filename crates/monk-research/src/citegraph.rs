//! The citation graph, three ways:
//!
//! - **cites**: an edge from each note to each source it cites (`cites`
//!   and `sources` properties, `[@key]` in the text), citations no note
//!   answers included as missing nodes;
//! - **co-citation**: sources cited together, weighted by how many notes
//!   cite both (they are probably about the same thing);
//! - **coupling** (bibliographic coupling): notes that cite the same
//!   sources, weighted by how many they share.

use std::collections::{BTreeMap, HashMap};

use monk_vault::Relation;

use crate::corpus::{Corpus, is_type};
use crate::reference::Reference;

/// Which graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Note -> source.
    #[default]
    Cites,
    /// Source -- source, cited together.
    CoCitation,
    /// Note -- note, citing the same sources.
    Coupling,
}

impl Mode {
    /// Every mode, with its label.
    pub const ALL: [(Mode, &'static str); 3] = [
        (Mode::Cites, "Cites"),
        (Mode::CoCitation, "Co-citation"),
        (Mode::Coupling, "Coupling"),
    ];
}

/// A node of the citation graph.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// A vault path, or `@key` for a citation no note answers.
    pub key: String,
    /// What to show: `Walker 2017` for a source, else the title.
    pub label: String,
    /// The note's full title.
    pub title: String,
    /// The vault path, for notes.
    pub path: Option<String>,
    /// A `Source` note.
    pub source: bool,
    /// How many notes cite it.
    pub cited_by: usize,
    /// Year, for sources.
    pub year: Option<i32>,
}

/// An edge, with its weight (1 for a citation).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Edge {
    /// Node key.
    pub from: String,
    /// Node key.
    pub to: String,
    /// How many citations it stands for.
    pub weight: usize,
}

/// A citation graph.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CiteGraph {
    /// Nodes, sources first, then by key.
    pub nodes: Vec<Node>,
    /// Edges, heaviest first.
    pub edges: Vec<Edge>,
}

/// The graph of `mode`, with edges lighter than `min_weight` dropped
/// (and the nodes they leave alone).
pub fn cite_graph(corpus: &Corpus<'_>, mode: Mode, min_weight: usize) -> CiteGraph {
    // Who cites what: citing note -> cited keys (paths, or `@key`).
    let mut cites: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut cited_by: HashMap<String, usize> = HashMap::new();
    for e in corpus
        .edges
        .iter()
        .filter(|e| e.relation == Relation::Cites)
    {
        let key = match e.to {
            Some(t) => corpus.notes[t].path.clone(),
            None if e.target.starts_with('@') => e.target.clone(),
            None => continue,
        };
        let list = cites.entry(e.from).or_default();
        if !list.contains(&key) {
            list.push(key.clone());
            *cited_by.entry(key).or_default() += 1;
        }
    }
    let mut weights: BTreeMap<(String, String), usize> = BTreeMap::new();
    match mode {
        Mode::Cites => {
            for (from, keys) in &cites {
                for k in keys {
                    weights.insert((corpus.notes[*from].path.clone(), k.clone()), 1);
                }
            }
        }
        Mode::CoCitation => {
            for keys in cites.values() {
                let mut keys = keys.clone();
                keys.sort();
                for (i, a) in keys.iter().enumerate() {
                    for b in &keys[i + 1..] {
                        *weights.entry((a.clone(), b.clone())).or_default() += 1;
                    }
                }
            }
        }
        Mode::Coupling => {
            let mut by_cited: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
            for (from, keys) in &cites {
                for k in keys {
                    by_cited.entry(k).or_default().push(*from);
                }
            }
            for citing in by_cited.values() {
                for (i, a) in citing.iter().enumerate() {
                    for b in &citing[i + 1..] {
                        let (a, b) = (&corpus.notes[*a].path, &corpus.notes[*b].path);
                        let pair = if a < b {
                            (a.clone(), b.clone())
                        } else {
                            (b.clone(), a.clone())
                        };
                        *weights.entry(pair).or_default() += 1;
                    }
                }
            }
        }
    }
    let mut edges: Vec<Edge> = weights
        .into_iter()
        .filter(|(_, w)| *w >= min_weight.max(1))
        .map(|((from, to), weight)| Edge { from, to, weight })
        .collect();
    edges.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.cmp(b)));

    let mut keys: Vec<&String> = edges.iter().flat_map(|e| [&e.from, &e.to]).collect();
    keys.sort();
    keys.dedup();
    let mut nodes: Vec<Node> = keys
        .into_iter()
        .map(|key| {
            let count = cited_by.get(key).copied().unwrap_or(0);
            match corpus.index_of(key) {
                Some(i) => {
                    let note = corpus.notes[i];
                    let source = is_type(note, "Source");
                    let r = source.then(|| Reference::from_note(note));
                    Node {
                        key: key.clone(),
                        label: r
                            .as_ref()
                            .map_or_else(|| note.title.clone(), Reference::short),
                        title: note.title.clone(),
                        path: Some(note.path.clone()),
                        source,
                        cited_by: count,
                        year: r.and_then(|r| r.year),
                    }
                }
                None => Node {
                    key: key.clone(),
                    label: key.clone(),
                    title: format!("{key} (no note has this citekey)"),
                    path: None,
                    source: false,
                    cited_by: count,
                    year: None,
                },
            }
        })
        .collect();
    nodes.sort_by(|a, b| b.source.cmp(&a.source).then_with(|| a.key.cmp(&b.key)));
    CiteGraph { nodes, edges }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::tests::notes;

    #[test]
    fn three_views_of_who_cites_what() {
        let vault = notes(&[
            (
                "S/A.md",
                "---\ntype: Source\ncitekey: a\nyear: 2001\nauthors: [Ann Lee]\n---\n# A\n",
            ),
            ("S/B.md", "---\ntype: Source\ncitekey: b\n---\n# B\n"),
            ("N/One.md", "# One\n[@a; @b] and [@ghost]\n"),
            (
                "N/Two.md",
                "---\nsources: [\"[[A]]\", \"[[B]]\"]\n---\n# Two\n",
            ),
            ("N/Three.md", "# Three\n[@a]\n"),
        ]);
        let c = Corpus::new(&vault, None, None);

        let g = cite_graph(&c, Mode::Cites, 1);
        assert_eq!(g.edges.len(), 6);
        let a = g.nodes.iter().find(|n| n.key == "S/A.md").unwrap();
        assert_eq!(
            (a.label.as_str(), a.cited_by, a.source),
            ("Lee 2001", 3, true)
        );
        assert!(
            g.nodes
                .iter()
                .any(|n| n.key == "@ghost" && n.path.is_none())
        );

        let g = cite_graph(&c, Mode::CoCitation, 2);
        assert_eq!(
            g.edges,
            [Edge {
                from: "S/A.md".into(),
                to: "S/B.md".into(),
                weight: 2
            }]
        );

        let g = cite_graph(&c, Mode::Coupling, 2);
        assert_eq!(
            g.edges,
            [Edge {
                from: "N/One.md".into(),
                to: "N/Two.md".into(),
                weight: 2
            }]
        );
        assert_eq!(g.nodes.len(), 2);
    }
}
