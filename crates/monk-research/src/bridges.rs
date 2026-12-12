//! Bridges between distant parts of the vault (docs/research.md): notes
//! that say much the same thing but sit in different fields, or far apart
//! in the link graph: "synaptic downscaling" in neuroscience and "weight
//! decay" in machine learning. They are suggestions: accepting one is a
//! reviewed write (`same_as`, or a "See also" link), dismissing one is
//! remembered by its key.
//!
//! Pure: the caller gives each note's chunks as unit vectors (from
//! `monk-embed`, as semantic search embeds them), so the tests use fixed
//! vectors and nothing here needs the graph store.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use monk_core::ident::IdKind;
use monk_vault::Relation;

use crate::corpus::{Corpus, is_type};
use crate::discourse::NoteRef;

/// A note's text in pieces, each with its unit vector.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteChunks {
    /// Index in [`Corpus::notes`].
    pub note: usize,
    /// `(text, unit vector)` per chunk.
    pub chunks: Vec<(String, Vec<f32>)>,
}

/// What to look for.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// The lowest similarity of two notes' mean vectors, 0 to 1.
    pub min_similarity: f32,
    /// Note types to pair (case ignored).
    pub kinds: Vec<String>,
    /// Two notes in the same cluster bridge only this many links apart
    /// (or more, or unconnected).
    pub min_hops: usize,
    /// At most this many suggestions.
    pub limit: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            min_similarity: 0.6,
            kinds: vec!["Concept".into(), "Claim".into(), "Hypothesis".into()],
            min_hops: 3,
            limit: 50,
        }
    }
}

/// One suggested bridge.
#[derive(Debug, Clone, PartialEq)]
pub struct Bridge {
    /// One end.
    pub a: NoteRef,
    /// The other end.
    pub b: NoteRef,
    /// The cluster (field) of each end.
    pub clusters: (String, String),
    /// Similarity of their mean vectors (1 for a shared id).
    pub similarity: f32,
    /// What the list is sorted by: similarity, less for the same cluster.
    pub score: f32,
    /// Links between them, when 6 or fewer.
    pub hops: Option<usize>,
    /// The closest pair of passages, one from each end.
    pub why: Option<(String, String)>,
    /// The id both carry (`Wikidata Q35831`), for a match by id.
    pub shared_id: Option<String>,
    /// Stays the same for the same two notes: what a dismissal records.
    pub key: String,
}

/// The key of a bridge between two paths, in either order.
pub fn bridge_key(a: &str, b: &str) -> String {
    let (x, y) = if a <= b { (a, b) } else { (b, a) };
    format!("{x}|{y}")
}

/// The name of the cluster of notes in no field and linked to none.
pub const UNFILED: &str = "Unfiled";

/// Each note's cluster: its first field's title; a field's own title for
/// a `Field` note; else the cluster most of its neighbours have (label
/// propagation over links, a fixed number of rounds, ties to the
/// alphabetically first, so the same vault always gives the same answer);
/// else [`UNFILED`].
pub fn clusters(c: &Corpus<'_>) -> Vec<String> {
    let adj = adjacency(c);
    let mut label: Vec<Option<String>> = (0..c.notes.len())
        .map(|i| {
            if is_type(c.notes[i], "Field") {
                return Some(c.notes[i].title.clone());
            }
            c.targets(i, Relation::InField)
                .first()
                .map(|&f| c.notes[f].title.clone())
        })
        .collect();
    let fixed: Vec<bool> = label.iter().map(Option::is_some).collect();
    for _ in 0..10 {
        let mut changed = false;
        let mut next = label.clone();
        for i in 0..c.notes.len() {
            if fixed[i] {
                continue;
            }
            let mut votes: BTreeMap<&str, usize> = BTreeMap::new();
            for &j in &adj[i] {
                if let Some(l) = &label[j] {
                    *votes.entry(l.as_str()).or_default() += 1;
                }
            }
            // BTreeMap order breaks ties alphabetically.
            let best = votes
                .iter()
                .fold(None::<(&str, usize)>, |best, (l, n)| match best {
                    Some((_, m)) if m >= *n => best,
                    _ => Some((l, *n)),
                })
                .map(|(l, _)| l.to_owned());
            if best.is_some() && best != label[i] {
                next[i] = best;
                changed = true;
            }
        }
        label = next;
        if !changed {
            break;
        }
    }
    label
        .into_iter()
        .map(|l| l.unwrap_or_else(|| UNFILED.to_owned()))
        .collect()
}

/// Undirected links between notes: typed relations and plain wikilinks.
fn adjacency(c: &Corpus<'_>) -> Vec<Vec<usize>> {
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for (i, n) in c.notes.iter().enumerate() {
        let stem = n.path.trim_end_matches(".md");
        by_name.insert(stem.to_lowercase(), i);
        by_name.insert(stem.rsplit('/').next().unwrap_or(stem).to_lowercase(), i);
        by_name.entry(n.title.to_lowercase()).or_insert(i);
    }
    let mut sets: Vec<HashSet<usize>> = vec![HashSet::new(); c.notes.len()];
    let mut join = |a: usize, b: usize| {
        if a != b {
            sets[a].insert(b);
            sets[b].insert(a);
        }
    };
    for e in &c.edges {
        if let Some(t) = e.to {
            join(e.from, t);
        }
    }
    for (i, n) in c.notes.iter().enumerate() {
        for l in &n.links {
            if let Some(&j) = by_name.get(&l.target.to_lowercase()) {
                join(i, j);
            }
        }
    }
    sets.into_iter()
        .map(|s| {
            let mut v: Vec<usize> = s.into_iter().collect();
            v.sort_unstable();
            v
        })
        .collect()
}

/// Links from `a` to `b`, up to `max`.
fn hops(adj: &[Vec<usize>], a: usize, b: usize, max: usize) -> Option<usize> {
    let mut seen = vec![false; adj.len()];
    let mut queue = VecDeque::from([(a, 0)]);
    seen[a] = true;
    while let Some((i, d)) = queue.pop_front() {
        if i == b {
            return Some(d);
        }
        if d == max {
            continue;
        }
        for &j in &adj[i] {
            if !seen[j] {
                seen[j] = true;
                queue.push_back((j, d + 1));
            }
        }
    }
    None
}

fn mean(chunks: &[(String, Vec<f32>)]) -> Option<Vec<f32>> {
    let dim = chunks.first()?.1.len();
    let mut v = vec![0.0f32; dim];
    for (_, c) in chunks {
        for (x, y) in v.iter_mut().zip(c) {
            *x += y;
        }
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm == 0.0 {
        return None;
    }
    v.iter_mut().for_each(|x| *x /= norm);
    Some(v)
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// A passage cut to a line's length.
fn excerpt(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(160) {
        Some((at, _)) => format!("{}\u{2026}", &s[..at]),
        None => s,
    }
}

/// Bridges by meaning: pairs of `opts.kinds` notes whose text is alike
/// but which sit in different clusters, or far apart in one. Notes that
/// already link to each other, or are `same_as`, are left out; so are
/// pairs whose key is in `settled` (accepted or dismissed).
pub fn bridges(
    c: &Corpus<'_>,
    chunks: &[NoteChunks],
    opts: &Options,
    settled: &HashSet<String>,
) -> Vec<Bridge> {
    let adj = adjacency(c);
    let cluster = clusters(c);
    let wanted = |i: usize| opts.kinds.iter().any(|k| is_type(c.notes[i], k));
    let notes: Vec<(usize, Vec<f32>, &NoteChunks)> = chunks
        .iter()
        .filter(|n| n.note < c.notes.len() && wanted(n.note))
        .filter_map(|n| Some((n.note, mean(&n.chunks)?, n)))
        .collect();
    let mut out = Vec::new();
    for (x, (i, vi, ci)) in notes.iter().enumerate() {
        for (j, vj, cj) in &notes[x + 1..] {
            let (i, j) = (*i, *j);
            let key = bridge_key(&c.notes[i].path, &c.notes[j].path);
            if settled.contains(&key) {
                continue;
            }
            let sim = cosine(vi, vj);
            if sim < opts.min_similarity {
                continue;
            }
            let h = hops(&adj, i, j, 6);
            if h.is_some_and(|h| h <= 1) {
                continue;
            }
            let same = cluster[i] == cluster[j];
            let factor = match (same, h) {
                (false, _) => 1.0,
                (true, None) => 0.8,
                (true, Some(h)) if h >= opts.min_hops => 0.7,
                (true, Some(_)) => continue,
            };
            let why = ci
                .chunks
                .iter()
                .flat_map(|(ta, va)| {
                    cj.chunks
                        .iter()
                        .map(move |(tb, vb)| (cosine(va, vb), ta, tb))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, a, b)| (excerpt(a), excerpt(b)));
            out.push(Bridge {
                a: note_ref(c, i),
                b: note_ref(c, j),
                clusters: (cluster[i].clone(), cluster[j].clone()),
                similarity: sim,
                score: sim * factor,
                hops: h,
                why,
                shared_id: None,
                key,
            });
        }
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.key.cmp(&b.key)));
    out.truncate(opts.limit);
    out
}

fn note_ref(c: &Corpus<'_>, i: usize) -> NoteRef {
    let n = c.notes[i];
    NoteRef {
        path: n.path.clone(),
        title: n.title.clone(),
        note_type: n.note_type.clone(),
    }
}

/// Notes that carry the same Wikidata or MeSH id (or DOI, …) but are not
/// linked `same_as`: the same thing written twice.
pub fn id_matches(c: &Corpus<'_>, settled: &HashSet<String>) -> Vec<Bridge> {
    let cluster = clusters(c);
    let mut by_id: BTreeMap<(IdKind, String), Vec<usize>> = BTreeMap::new();
    for i in 0..c.notes.len() {
        for kind in [IdKind::Wikidata, IdKind::Mesh] {
            if let Some(id) = c.text(i, kind.as_str()).and_then(|v| kind.normalize(&v)) {
                by_id.entry((kind, id)).or_default().push(i);
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for ((kind, id), group) in by_id {
        for (x, &i) in group.iter().enumerate() {
            for &j in &group[x + 1..] {
                let key = bridge_key(&c.notes[i].path, &c.notes[j].path);
                let linked = c.targets(i, Relation::SameAs).contains(&j)
                    || c.targets(j, Relation::SameAs).contains(&i);
                if linked || settled.contains(&key) || !seen.insert(key.clone()) {
                    continue;
                }
                out.push(Bridge {
                    a: note_ref(c, i),
                    b: note_ref(c, j),
                    clusters: (cluster[i].clone(), cluster[j].clone()),
                    similarity: 1.0,
                    score: 1.0,
                    hops: None,
                    why: None,
                    shared_id: Some(format!("{} {id}", kind.label())),
                    key,
                });
            }
        }
    }
    out
}

/// A row of the concepts table.
#[derive(Debug, Clone, PartialEq)]
pub struct ConceptRow {
    /// The concept.
    pub note: NoteRef,
    /// Its `definition`.
    pub definition: Option<String>,
    /// Its fields' titles.
    pub fields: Vec<String>,
    /// Its cluster.
    pub cluster: String,
    /// `wikidata`, normalised.
    pub wikidata: Option<String>,
    /// `mesh`, normalised.
    pub mesh: Option<String>,
    /// Its `same_as` notes, both directions.
    pub same_as: Vec<NoteRef>,
    /// How many notes link to it.
    pub used_by: usize,
}

/// Every `Concept` (and `Field`), in vault order.
pub fn concepts(c: &Corpus<'_>) -> Vec<ConceptRow> {
    let cluster = clusters(c);
    let adj = adjacency(c);
    (0..c.notes.len())
        .filter(|&i| is_type(c.notes[i], "Concept") || is_type(c.notes[i], "Field"))
        .map(|i| {
            let mut same: Vec<usize> = c.targets(i, Relation::SameAs);
            for j in c.sources(i, Relation::SameAs) {
                if !same.contains(&j) {
                    same.push(j);
                }
            }
            ConceptRow {
                note: note_ref(c, i),
                definition: c.text(i, "definition"),
                fields: c
                    .targets(i, Relation::InField)
                    .into_iter()
                    .map(|f| c.notes[f].title.clone())
                    .collect(),
                cluster: cluster[i].clone(),
                wikidata: c
                    .text(i, "wikidata")
                    .and_then(|v| IdKind::Wikidata.normalize(&v)),
                mesh: c.text(i, "mesh").and_then(|v| IdKind::Mesh.normalize(&v)),
                same_as: same.into_iter().map(|j| note_ref(c, j)).collect(),
                used_by: adj[i].len(),
            }
        })
        .collect()
}

/// Links between clusters: how connected each pair of fields is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldMap {
    /// The clusters, largest first.
    pub fields: Vec<String>,
    /// Notes in each cluster, in `fields` order.
    pub sizes: Vec<usize>,
    /// `links[a][b]`: links between a note in `a` and one in `b`.
    pub links: Vec<Vec<usize>>,
}

/// The field map: clusters and the links between them.
pub fn field_map(c: &Corpus<'_>) -> FieldMap {
    let cluster = clusters(c);
    let adj = adjacency(c);
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    for l in &cluster {
        *sizes.entry(l.as_str()).or_default() += 1;
    }
    let mut fields: Vec<(&str, usize)> = sizes.into_iter().collect();
    fields.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let at: HashMap<&str, usize> = fields
        .iter()
        .enumerate()
        .map(|(k, (f, _))| (*f, k))
        .collect();
    let mut links = vec![vec![0; fields.len()]; fields.len()];
    for (i, near) in adj.iter().enumerate() {
        for &j in near {
            if i < j {
                let (a, b) = (at[cluster[i].as_str()], at[cluster[j].as_str()]);
                links[a][b] += 1;
                if a != b {
                    links[b][a] += 1;
                }
            }
        }
    }
    FieldMap {
        fields: fields.iter().map(|(f, _)| (*f).to_owned()).collect(),
        sizes: fields.iter().map(|(_, n)| *n).collect(),
        links,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::tests::notes;

    fn vault() -> Vec<monk_core::Note> {
        notes(&[
            ("Fields/Neuro.md", "---\ntype: Field\n---\n# Neuro\n"),
            ("Fields/ML.md", "---\ntype: Field\n---\n# ML\n"),
            (
                "Concepts/Downscaling.md",
                "---\ntype: Concept\nfields: [\"[[Neuro]]\"]\nwikidata: Q1\n---\n# Downscaling\n",
            ),
            (
                "Concepts/Weight decay.md",
                "---\ntype: Concept\nfields: [\"[[ML]]\"]\n---\n# Weight decay\n",
            ),
            (
                "Concepts/Replay.md",
                "---\ntype: Concept\nfields: [\"[[Neuro]]\"]\n---\n# Replay\nSee [[Downscaling]].\n",
            ),
            (
                "Concepts/Sleep.md",
                "---\ntype: Concept\nwikidata: https://www.wikidata.org/wiki/Q1\n---\n# Sleep\nAbout [[Replay]].\n",
            ),
            ("Notes/Loose.md", "# Loose\n"),
        ])
    }

    fn v(x: &[f32]) -> Vec<f32> {
        let n = x.iter().map(|a| a * a).sum::<f32>().sqrt();
        x.iter().map(|a| a / n).collect()
    }

    /// `(path, [(text, vector)])` per note.
    type Rows<'a> = [(&'a str, &'a [(&'a str, &'a [f32])])];

    fn chunks(c: &Corpus<'_>, rows: &Rows<'_>) -> Vec<NoteChunks> {
        rows.iter()
            .map(|(path, cs)| NoteChunks {
                note: c.index_of(path).unwrap(),
                chunks: cs.iter().map(|(t, x)| ((*t).to_owned(), v(x))).collect(),
            })
            .collect()
    }

    #[test]
    fn clusters_come_from_fields_then_neighbours() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let cl = clusters(&c);
        let of = |p: &str| cl[c.index_of(p).unwrap()].as_str();
        assert_eq!(of("Concepts/Downscaling.md"), "Neuro");
        assert_eq!(of("Concepts/Weight decay.md"), "ML");
        assert_eq!(of("Fields/ML.md"), "ML");
        assert_eq!(of("Concepts/Sleep.md"), "Neuro", "linked to Replay");
        assert_eq!(of("Notes/Loose.md"), UNFILED);
    }

    #[test]
    fn alike_notes_in_different_fields_bridge() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let ch = chunks(
            &c,
            &[
                (
                    "Concepts/Downscaling.md",
                    &[
                        ("weights shrink in sleep", &[1.0, 0.1, 0.0]),
                        ("other", &[0.0, 0.0, 1.0]),
                    ],
                ),
                (
                    "Concepts/Weight decay.md",
                    &[("weights shrink each step", &[1.0, 0.0, 0.0])],
                ),
                ("Concepts/Replay.md", &[("replay", &[0.9, 0.2, 0.0])]),
            ],
        );
        let opts = Options {
            min_similarity: 0.5,
            ..Options::default()
        };
        let found = bridges(&c, &ch, &opts, &HashSet::new());
        let pairs: Vec<(&str, &str)> = found
            .iter()
            .map(|b| (b.a.title.as_str(), b.b.title.as_str()))
            .collect();
        // Downscaling and Replay link directly: no bridge.
        assert!(!pairs.contains(&("Downscaling", "Replay")));
        assert!(pairs.contains(&("Downscaling", "Weight decay")));
        let b = found
            .iter()
            .find(|b| b.b.title == "Weight decay" && b.a.title == "Downscaling")
            .unwrap();
        assert_eq!(b.clusters, ("Neuro".into(), "ML".into()));
        assert_eq!(
            b.why,
            Some((
                "weights shrink in sleep".into(),
                "weights shrink each step".into()
            ))
        );
        // Dismissed, it stays away.
        let settled = HashSet::from([b.key.clone()]);
        assert!(
            bridges(&c, &ch, &opts, &settled)
                .iter()
                .all(|x| x.key != b.key)
        );
        // Above the bar only.
        let strict = Options {
            min_similarity: 0.999,
            ..Options::default()
        };
        assert!(bridges(&c, &ch, &strict, &HashSet::new()).is_empty());
    }

    #[test]
    fn shared_ids_are_matches() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let found = id_matches(&c, &HashSet::new());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].shared_id.as_deref(), Some("Wikidata Q1"));
        let rows = concepts(&c);
        let sleep = rows.iter().find(|r| r.note.title == "Sleep").unwrap();
        assert_eq!(sleep.wikidata.as_deref(), Some("Q1"));
    }

    #[test]
    fn the_field_map_counts_links_between_clusters() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let m = field_map(&c);
        let at = |f: &str| m.fields.iter().position(|x| x == f).unwrap();
        assert_eq!(m.fields[0], "Neuro", "largest first");
        // Weight decay is in ML (IN_FIELD to ML): links within ML.
        assert!(m.links[at("ML")][at("ML")] >= 1);
        assert_eq!(
            m.links[at("Neuro")][at("ML")],
            m.links[at("ML")][at("Neuro")]
        );
    }
}
