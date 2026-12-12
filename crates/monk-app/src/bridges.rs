//! Bridges behind the window (docs/research.md): suggestions between
//! fields, concepts with their Wikidata and MeSH ids, the field map, and
//! the same work, person or concept in the user's other vaults (read-only,
//! from long-term memory).
//!
//! Suggestions embed the candidate notes with the vault's `[embed]` model
//! (no network; `monk model fetch` gets the model, `model = "hash"` works
//! without one). Accepting one is a [`Plan`]; dismissing one is recorded
//! in `.monk/research/dismissed.toml`. Ontology lookups are the only
//! network here, from a button, cached in `.monk/cache/lookup/`.

use std::collections::{BTreeMap, HashSet};

use monk_graph::params;
use monk_research::bridges::{self, Bridge, ConceptRow, FieldMap, NoteChunks, Options};
use monk_research::fetch::{Cached, Fetch};
use monk_research::ontology::{self, Candidate};
use monk_vault::{FileOp, frontmatter};
use serde_json::Value;

use crate::research::Plan;
use crate::{App, AppError};

/// What the suggestions page shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BridgeView {
    /// Notes alike in meaning across fields, best first.
    pub suggestions: Vec<Bridge>,
    /// Notes that carry the same ontology id but are not `same_as`.
    pub matches: Vec<Bridge>,
    /// The embedding model used.
    pub model: String,
    /// How many notes were compared.
    pub compared: usize,
}

/// How to accept a bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accept {
    /// `same_as: [[other]]` on the first note: the same thing.
    SameAs,
    /// A "See also" line at the end of the first note: related.
    SeeAlso,
}

/// A note about the same thing in another vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elsewhere {
    /// The vault's name in long-term memory.
    pub vault: String,
    /// The note's title there.
    pub title: String,
    /// Its path there.
    pub path: String,
    /// It has left that vault.
    pub archived: bool,
}

/// Why "other vaults" has nothing to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoMemory {
    /// There is no memory store yet.
    NoStore,
    /// The note has no type, so no entity.
    NoEntity,
    /// The store could not be read.
    Failed(String),
}

impl App {
    /// Suggested bridges and id matches, at or above `min_similarity`.
    /// Embeds every Concept, Claim and Hypothesis: run it off the
    /// window's thread.
    pub fn bridges(&self, min_similarity: f32, settled_too: bool) -> Result<BridgeView, AppError> {
        let cfg = &self.config().embed;
        let embedder = monk_embed::open(cfg, self.root()).map_err(|e| {
            AppError::Invalid(format!(
                "no embedding model ({e}): run `monk model fetch`, or set [embed] model = \"hash\""
            ))
        })?;
        let settled = match settled_too {
            true => HashSet::new(),
            false => self.dismissed().bridges.into_iter().collect(),
        };
        let opts = Options {
            min_similarity,
            ..Options::default()
        };
        let max_chars = self.config().embed.chunk_chars;
        self.with_corpus(|c| {
            let wanted: Vec<usize> = (0..c.notes.len())
                .filter(|&i| {
                    opts.kinds
                        .iter()
                        .any(|k| monk_research::corpus::is_type(c.notes[i], k))
                })
                .collect();
            let mut chunks = Vec::with_capacity(wanted.len());
            for &i in &wanted {
                let n = c.notes[i];
                let parts = monk_embed::chunk::chunks(&n.body, max_chars);
                let mut texts: Vec<String> = parts.iter().map(|p| p.embed_text(&n.title)).collect();
                // A concept's definition says what it is in one line.
                if let Some(d) = c.text(i, "definition") {
                    texts.push(format!("{}: {d}", n.title));
                }
                if texts.is_empty() {
                    continue;
                }
                let shown: Vec<String> = parts
                    .iter()
                    .map(|p| p.text.clone())
                    .chain(c.text(i, "definition"))
                    .collect();
                let vectors = embedder.embed(&texts);
                chunks.push(NoteChunks {
                    note: i,
                    chunks: shown.into_iter().zip(vectors).collect(),
                });
            }
            Ok(BridgeView {
                suggestions: bridges::bridges(c, &chunks, &opts, &settled),
                matches: bridges::id_matches(c, &settled),
                model: embedder.name().to_owned(),
                compared: chunks.len(),
            })
        })
    }

    /// Every concept and field, with its ids and `same_as`.
    pub fn concepts(&self) -> Vec<ConceptRow> {
        self.with_corpus(bridges::concepts)
    }

    /// Clusters and the links between them.
    pub fn field_map(&self) -> FieldMap {
        self.with_corpus(bridges::field_map)
    }

    /// Plan accepting the bridge from `a` to `b`.
    pub fn plan_bridge(&self, a: &str, b: &str, how: Accept) -> Result<Plan, AppError> {
        let (text, hash) = self.vault.read_text(a)?;
        let link = format!("[[{}]]", link_name(b));
        let new = match how {
            Accept::SameAs => {
                let mut list: Vec<Value> = self
                    .with_corpus(|c| {
                        c.index_of(a).and_then(|i| {
                            c.notes[i]
                                .frontmatter
                                .get("same_as")
                                .and_then(Value::as_array)
                                .cloned()
                        })
                    })
                    .unwrap_or_default();
                list.push(Value::String(link.clone()));
                frontmatter::set_property(&text, "same_as", &Value::Array(list))
            }
            Accept::SeeAlso => format!("{}\n\nSee also {link}.\n", text.trim_end()),
        };
        let what = match how {
            Accept::SameAs => "same_as",
            Accept::SeeAlso => "See also",
        };
        Ok(self.plan_of(
            format!("Bridge {} and {}", link_name(a), link_name(b)),
            format!("{what} {link} in {a}"),
            vec![FileOp::Put {
                path: a.to_owned(),
                base_hash: Some(hash),
                content: new.into_bytes(),
            }],
            Vec::new(),
        ))
    }

    /// Search Wikidata and MeSH for the concept at `path` (its title).
    /// Network, cached.
    pub fn lookup_concept(
        &self,
        path: &str,
        fetch: &dyn Fetch,
    ) -> Result<Vec<Candidate>, AppError> {
        let term = self
            .with_corpus(|c| c.index_of(path).map(|i| c.notes[i].title.clone()))
            .ok_or_else(|| AppError::Invalid(format!("{path} is not a note")))?;
        let cached = Cached::new(fetch, self.lookup_cache());
        Ok(ontology::search(&cached, &term)?)
    }

    /// Plan setting the note's `wikidata` and `mesh` from a candidate.
    pub fn plan_concept_ids(&self, path: &str, pick: &Candidate) -> Result<Plan, AppError> {
        let (mut text, hash) = self.vault.read_text(path)?;
        let mut set = Vec::new();
        for (key, value) in [("wikidata", &pick.wikidata), ("mesh", &pick.mesh)] {
            if let Some(v) = value {
                text = frontmatter::set_property(&text, key, &Value::String(v.clone()));
                set.push(format!("{key}: {v}"));
            }
        }
        Ok(self.plan_of(
            format!("Ids for {}", link_name(path)),
            set.join(", "),
            vec![FileOp::Put {
                path: path.to_owned(),
                base_hash: Some(hash),
                content: text.into_bytes(),
            }],
            Vec::new(),
        ))
    }

    /// This vault's name in long-term memory: `[memory] vault`, else the
    /// folder's name.
    pub fn memory_vault_name(&self) -> String {
        let name = self.config().memory.vault.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
        self.root()
            .canonicalize()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "vault".into())
    }

    /// Notes about the same entity as the note at `path` in the user's
    /// other vaults, from long-term memory, read-only.
    pub fn elsewhere(&self, path: &str) -> Result<Vec<Elsewhere>, NoMemory> {
        let key = self
            .with_corpus(|c| {
                let i = c.index_of(path)?;
                monk_memory::promote::entity_of(c.notes[i]).map(|(k, _, _)| k)
            })
            .ok_or(NoMemory::NoEntity)?;
        let cfg = self.config();
        let reader = monk_memory::MemoryStore::reader(
            &cfg.graph.relate_bin,
            &cfg.memory_store_path(),
            cfg.memory.timeout_secs,
        )
        .ok_or(NoMemory::NoStore)?;
        let rows = reader
            .query(
                "MATCH (n:Note)-[:ABOUT]->(e:Entity {key: $key})
                 WHERE n.vault <> $vault
                 RETURN n.vault AS vault, n.title AS title, n.path AS path,
                        n.archived_at IS NOT NULL AS archived
                 ORDER BY vault, title LIMIT 50",
                &params! { "key" => key, "vault" => self.memory_vault_name() },
            )
            .map_err(|e| NoMemory::Failed(e.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let s = |k: &str| {
                    r.get(k)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                Elsewhere {
                    vault: s("vault"),
                    title: s("title"),
                    path: s("path"),
                    archived: r.get("archived").and_then(Value::as_bool).unwrap_or(false),
                }
            })
            .collect())
    }

    /// Bridges between `a` and `b` clusters only, from `view`.
    pub fn bridges_between<'v>(view: &'v BridgeView, a: &str, b: &str) -> Vec<&'v Bridge> {
        view.suggestions
            .iter()
            .chain(view.matches.iter())
            .filter(|x| {
                let (p, q) = (&x.clusters.0, &x.clusters.1);
                (p == a && q == b) || (p == b && q == a)
            })
            .collect()
    }
}

/// Suggestions between each pair of clusters, for the field map.
pub fn counts_by_pair(view: &BridgeView) -> BTreeMap<(String, String), usize> {
    let mut out = BTreeMap::new();
    for b in view.suggestions.iter().chain(view.matches.iter()) {
        let (x, y) = (&b.clusters.0, &b.clusters.1);
        let pair = if x <= y {
            (x.clone(), y.clone())
        } else {
            (y.clone(), x.clone())
        };
        *out.entry(pair).or_default() += 1;
    }
    out
}

fn link_name(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use monk_research::fetch::Canned;

    use super::*;

    fn vault() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        crate::init_research_vault(dir.path()).unwrap();
        // The hashed embedder: no model download in tests.
        let cfg = dir.path().join(".monk/config.toml");
        let text = fs::read_to_string(&cfg).unwrap();
        let text = text.replace("model = \"potion-base-8M\"", "model = \"hash\"");
        // Long-term memory in the test's folder, never the user's.
        let store = dir.path().join("no-memory");
        let text = text.replace(
            "store = \"\"",
            &format!("store = {:?}", store.display().to_string()),
        );
        assert!(text.contains("model = \"hash\""));
        fs::write(&cfg, text).unwrap();
        let w = |p: &str, t: &str| {
            let p = dir.path().join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, t).unwrap();
        };
        w("Fields/Neuro.md", "---\ntype: Field\n---\n# Neuro\n");
        w("Fields/ML.md", "---\ntype: Field\n---\n# ML\n");
        w(
            "Concepts/Synaptic downscaling.md",
            "---\ntype: Concept\nfields: [\"[[Neuro]]\"]\n---\n# Synaptic downscaling\n\nEvery weight shrinks in proportion toward a baseline, keeping capacity in bounds so the network generalises.\n",
        );
        w(
            "Concepts/Weight decay.md",
            "---\ntype: Concept\nfields: [\"[[ML]]\"]\n---\n# Weight decay\n\nEvery weight shrinks in proportion toward zero, keeping capacity in bounds so the network generalises.\n",
        );
        w(
            "Concepts/Sleep.md",
            "---\ntype: Concept\nfields: [\"[[Neuro]]\"]\n---\n# Sleep\n\nA recurring state of rest with slow-wave and REM stages.\n",
        );
        let app = App::open(dir.path()).unwrap();
        (dir, app)
    }

    #[test]
    fn alike_concepts_across_fields_are_suggested_and_accepted_by_review() {
        let (dir, app) = vault();
        let view = app.bridges(0.5, false).unwrap();
        assert_eq!(view.compared, 3);
        let b = view
            .suggestions
            .first()
            .expect("the two shrinking concepts bridge");
        let mut titles = [b.a.title.as_str(), b.b.title.as_str()];
        titles.sort_unstable();
        assert_eq!(titles, ["Synaptic downscaling", "Weight decay"]);

        let plan = app
            .plan_bridge(&b.a.path, &b.b.path, Accept::SameAs)
            .unwrap();
        assert!(
            !fs::read_to_string(dir.path().join(&b.a.path))
                .unwrap()
                .contains("same_as"),
            "a plan writes nothing"
        );
        app.apply_plan(&plan).unwrap();
        let after = app.bridges(0.5, false).unwrap();
        assert!(
            after.suggestions.iter().all(|x| x.key != b.key),
            "linked now, so no longer suggested"
        );

        // Dismissed is remembered.
        let first = &view.suggestions[0].key;
        app.dismiss_bridge(first, true).unwrap();
        assert!(app.dismissed().bridges.contains(first));
    }

    #[test]
    fn ontology_ids_are_looked_up_then_planned() {
        let (dir, app) = vault();
        let fetch = Canned::new()
            .with(
                "https://www.wikidata.org/w/api.php?action=wbsearchentities&format=json&language=en&type=item&limit=7&search=Sleep",
                r#"{"search": [{"id": "Q35831", "label": "sleep"}]}"#,
            )
            .with(
                "https://www.wikidata.org/w/api.php?action=wbgetentities&format=json&props=claims&ids=Q35831",
                r#"{"entities": {"Q35831": {"claims": {"P486": [{"mainsnak": {"datavalue": {"value": "D012890"}}}]}}}}"#,
            );
        let found = app.lookup_concept("Concepts/Sleep.md", &fetch).unwrap();
        assert_eq!(found[0].mesh.as_deref(), Some("D012890"));
        let plan = app
            .plan_concept_ids("Concepts/Sleep.md", &found[0])
            .unwrap();
        app.apply_plan(&plan).unwrap();
        let text = fs::read_to_string(dir.path().join("Concepts/Sleep.md")).unwrap();
        assert!(
            text.contains("wikidata: Q35831") && text.contains("mesh: D012890"),
            "{text}"
        );
        // Cached: asking again stays offline.
        let offline = Canned::new();
        assert_eq!(
            app.lookup_concept("Concepts/Sleep.md", &offline)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn other_vaults_need_a_memory_store() {
        let (_dir, app) = vault();
        // The test's store path holds no store.
        assert_eq!(app.elsewhere("Concepts/Sleep.md"), Err(NoMemory::NoStore));
        assert_eq!(app.elsewhere("nope.md"), Err(NoMemory::NoEntity));
    }
}
