//! Semantic search and link suggestions (docs/adr/0012): notes cut into
//! `Chunk` nodes with embeddings, a vector index over them, and
//! `SUGGESTED_LINK` edges between notes that are alike but not linked.
//!
//! Chunks are derived from the vault like the rest of the projection. Only
//! chunks whose text (or the model) changed are embedded again.

use std::collections::{BTreeMap, HashMap, HashSet};

use monk_core::Note;
use monk_embed::{Embedder, chunks, cosine, normalize};
use serde_json::{Value, json};

use crate::{GraphError, Relate, Row, params};

/// The vector index over `Chunk.embedding`.
pub const CHUNK_INDEX: &str = "chunk_embedding";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ChunkReport {
    /// Chunks embedded in this run (new or changed).
    pub embedded: usize,
    /// Chunks left as they were.
    pub kept: usize,
    pub removed: usize,
    /// True when the model changed and every chunk was rebuilt.
    pub rebuilt: bool,
}

/// The model the graph's chunks were embedded with, and its dimension.
pub fn embedded_with(relate: &Relate) -> Result<Option<(String, usize)>, GraphError> {
    let rows = relate.query(
        "MATCH (m:Meta {key: 'embed'}) RETURN m.model AS model, m.dim AS dim",
        &params! {},
    )?;
    Ok(rows.first().and_then(|r| {
        Some((
            r.get("model")?.as_str()?.to_owned(),
            r.get("dim")?.as_u64()? as usize,
        ))
    }))
}

/// Bring the chunks of `notes` (a whole-vault scan) up to date.
pub fn sync_chunks(
    relate: &Relate,
    notes: &[Note],
    embedder: &dyn Embedder,
    max_chars: usize,
) -> Result<ChunkReport, GraphError> {
    let model = embedder.name().to_owned();
    let dim = embedder.dim();
    let mut report = ChunkReport::default();
    if embedded_with(relate)? != Some((model.clone(), dim)) {
        // A new model: its vectors cannot be compared with the old ones.
        relate.transaction(
            &[
                "MATCH (c:Chunk) DETACH DELETE c",
                "DROP INDEX chunk_embedding IF EXISTS",
            ],
            &params! {},
        )?;
        relate.transaction(
            &[
                "CREATE VECTOR INDEX chunk_embedding IF NOT EXISTS FOR (c:Chunk) ON (c.embedding)
                 OPTIONS {indexConfig: {`vector.dimensions`: $dim,
                                        `vector.similarity_function`: 'cosine'}}",
                "MERGE (m:Meta {key: 'embed'}) SET m.model = $model, m.dim = $dim",
            ],
            &params! { "model" => model.clone(), "dim" => dim },
        )?;
        report.rebuilt = true;
    }
    let existing: HashMap<String, String> = relate
        .query(
            "MATCH (c:Chunk) RETURN c.id AS id, c.hash AS hash",
            &params! {},
        )?
        .into_iter()
        .filter_map(|r| Some((text(&r, "id")?, text(&r, "hash").unwrap_or_default())))
        .collect();

    let mut wanted = HashSet::new();
    let mut rows = Vec::new();
    let mut texts = Vec::new();
    for n in notes {
        for c in chunks(&n.body, max_chars) {
            let id = format!("{}#{}", n.id.as_str(), c.ordinal);
            let embed_text = c.embed_text(&n.title);
            let hash = blake3::hash(format!("{model}\0{embed_text}").as_bytes())
                .to_hex()
                .to_string();
            if existing.get(&id) == Some(&hash) {
                report.kept += 1;
            } else {
                rows.push(json!({
                    "id": id, "note_id": n.id.as_str(), "ordinal": c.ordinal,
                    "heading": c.heading, "text": c.text, "line": c.line, "hash": hash,
                }));
                texts.push(embed_text);
            }
            wanted.insert(id);
        }
    }
    let gone: Vec<&String> = existing.keys().filter(|id| !wanted.contains(*id)).collect();
    report.removed = gone.len();
    report.embedded = rows.len();
    for (row, v) in rows.iter_mut().zip(embedder.embed(&texts)) {
        // A chunk with nothing to embed (all stop words, say) gets no vector,
        // so it is never a match.
        if v.iter().any(|x| *x != 0.0) {
            row["embedding"] = json!(v);
        }
    }
    relate.transaction(
        &[
            "UNWIND $gone AS id MATCH (c:Chunk {id: id}) DETACH DELETE c",
            "UNWIND $rows AS r MERGE (c:Chunk {id: r.id})
             SET c.note_id = r.note_id, c.ordinal = r.ordinal, c.heading = r.heading,
                 c.text = r.text, c.line = r.line, c.hash = r.hash, c.embedding = r.embedding",
            // Edges for new chunks, and for chunks whose note node was
            // written again.
            "MATCH (c:Chunk) WHERE NOT EXISTS { (:Note)-[:HAS_CHUNK]->(c) }
             MATCH (n:Note {id: c.note_id}) MERGE (n)-[:HAS_CHUNK]->(c)",
        ],
        &params! { "gone" => gone, "rows" => rows },
    )?;
    Ok(report)
}

/// A note found by meaning, with the chunk that matched best.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub id: String,
    pub path: String,
    pub title: String,
    pub heading: String,
    pub text: String,
    pub line: usize,
    /// Rebounded cosine similarity, 0..1 (0.5 is unrelated).
    pub score: f64,
}

/// The `limit` notes closest to `query`, best first, one hit per note.
/// `relate` should be read-only.
pub fn search(
    relate: &Relate,
    embedder: &dyn Embedder,
    query: &str,
    limit: usize,
) -> Result<Vec<Hit>, GraphError> {
    let want = embedder.name().to_owned();
    match embedded_with(relate)? {
        Some((m, d)) if m == want && d == embedder.dim() => {}
        have => {
            return Err(GraphError::NotEmbedded {
                want,
                have: have.map(|h| h.0),
            });
        }
    }
    let v = embedder.embed(&[query.to_owned()]).remove(0);
    if v.iter().all(|x| *x == 0.0) || limit == 0 {
        return Ok(Vec::new());
    }
    // Several chunks of one note can lead; ask for more and keep the best.
    let rows = relate.query(
        "CALL db.index.vector.queryNodes('chunk_embedding', $k, $v) YIELD node, score
         MATCH (n:Note {id: node.note_id})
         RETURN n.id AS id, n.path AS path, n.title AS title, node.heading AS heading,
                node.text AS text, node.line AS line, score",
        &params! { "k" => limit * 4, "v" => v },
    )?;
    let mut seen = HashSet::new();
    Ok(rows
        .iter()
        .filter_map(|r| {
            let id = text(r, "id")?;
            seen.insert(id.clone()).then(|| Hit {
                path: text(r, "path").unwrap_or_default(),
                title: text(r, "title").unwrap_or_default(),
                heading: text(r, "heading").unwrap_or_default(),
                text: text(r, "text").unwrap_or_default(),
                line: r.get("line").and_then(Value::as_u64).unwrap_or(0) as usize,
                score: r.get("score").and_then(Value::as_f64).unwrap_or(0.0),
                id,
            })
        })
        .take(limit)
        .collect())
}

/// Two notes alike enough to link, not yet linked.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub from: String,
    pub from_title: String,
    pub from_path: String,
    pub to: String,
    pub to_title: String,
    pub to_path: String,
    pub score: f64,
}

/// Recompute the open suggestions: note pairs whose mean chunk vectors score
/// at least `min_score` (rebounded, 0..1), that are not linked either way and
/// that the user has not dismissed, at most `per_note` for each note. Returns
/// how many are open.
pub fn suggest_links(
    relate: &Relate,
    min_score: f64,
    per_note: usize,
) -> Result<usize, GraphError> {
    let mut sums: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for r in relate.query(
        "MATCH (c:Chunk) WHERE c.embedding IS NOT NULL
         RETURN c.note_id AS id, c.embedding AS e",
        &params! {},
    )? {
        let (Some(id), Some(e)) = (text(&r, "id"), r.get("e").and_then(Value::as_array)) else {
            continue;
        };
        let e: Vec<f32> = e.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect();
        let sum = sums.entry(id).or_insert_with(|| vec![0.0; e.len()]);
        if sum.len() == e.len() {
            sum.iter_mut().zip(&e).for_each(|(s, x)| *s += x);
        }
    }
    let notes: Vec<(String, Vec<f32>)> = sums
        .into_iter()
        .map(|(id, mut v)| {
            normalize(&mut v);
            (id, v)
        })
        .collect();
    let mut skip: HashSet<(String, String)> = HashSet::new();
    for r in relate.query(
        "MATCH (a:Note)-[:LINKS_TO]->(b:Note) RETURN DISTINCT a.id AS a, b.id AS b
         UNION
         MATCH (a:Note)-[s:SUGGESTED_LINK]->(b:Note) WHERE s.status <> 'open'
         RETURN a.id AS a, b.id AS b",
        &params! {},
    )? {
        if let (Some(a), Some(b)) = (text(&r, "a"), text(&r, "b")) {
            skip.insert((b.clone(), a.clone()));
            skip.insert((a, b));
        }
    }
    let mut best: HashMap<&str, Vec<(f64, &str)>> = HashMap::new();
    for (i, (a, va)) in notes.iter().enumerate() {
        for (b, vb) in &notes[i + 1..] {
            let score = f64::from((1.0 + cosine(va, vb)) / 2.0);
            if score < min_score || skip.contains(&(a.clone(), b.clone())) {
                continue;
            }
            best.entry(a).or_default().push((score, b));
            best.entry(b).or_default().push((score, a));
        }
    }
    // Each note keeps its `per_note` best; a pair stays if either keeps it.
    let mut pairs: BTreeMap<(&str, &str), f64> = BTreeMap::new();
    for (a, mut list) in best {
        list.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(y.1)));
        for (score, b) in list.into_iter().take(per_note) {
            let key = if a < b { (a, b) } else { (b, a) };
            pairs.insert(key, score);
        }
    }
    let rows: Vec<Value> = pairs
        .iter()
        .map(|((a, b), s)| json!({"from": a, "to": b, "score": (s * 1000.0).round() / 1000.0}))
        .collect();
    relate.transaction(
        &[
            "MATCH ()-[s:SUGGESTED_LINK]->() WHERE s.status = 'open' DELETE s",
            "UNWIND $rows AS r MATCH (a:Note {id: r.from}), (b:Note {id: r.to})
             CREATE (a)-[:SUGGESTED_LINK {score: r.score, status: 'open'}]->(b)",
        ],
        &params! { "rows" => rows },
    )?;
    Ok(pairs.len())
}

/// The open suggestions, best first. The order is stable, so a number shown
/// by `monk suggest-links` names the same pair until the next recompute.
pub fn suggestions(relate: &Relate) -> Result<Vec<Suggestion>, GraphError> {
    let rows = relate.query(
        "MATCH (a:Note)-[s:SUGGESTED_LINK]->(b:Note) WHERE s.status = 'open'
         RETURN a.id AS from, a.title AS from_title, a.path AS from_path,
                b.id AS to, b.title AS to_title, b.path AS to_path, s.score AS score
         ORDER BY score DESC, from, to",
        &params! {},
    )?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            Some(Suggestion {
                from: text(r, "from")?,
                from_title: text(r, "from_title").unwrap_or_default(),
                from_path: text(r, "from_path").unwrap_or_default(),
                to: text(r, "to")?,
                to_title: text(r, "to_title").unwrap_or_default(),
                to_path: text(r, "to_path").unwrap_or_default(),
                score: r.get("score").and_then(Value::as_f64).unwrap_or(0.0),
            })
        })
        .collect())
}

/// Mark suggestions `applied` or `dismissed`; neither is suggested again.
pub fn settle_suggestions(
    relate: &Relate,
    pairs: &[(String, String)],
    status: &str,
) -> Result<(), GraphError> {
    let rows: Vec<Value> = pairs
        .iter()
        .map(|(a, b)| json!({"from": a, "to": b}))
        .collect();
    relate.transaction(
        &[
            "UNWIND $rows AS r MATCH (:Note {id: r.from})-[s:SUGGESTED_LINK]->(:Note {id: r.to})
           SET s.status = $status",
        ],
        &params! { "rows" => rows, "status" => status },
    )
}

fn text(r: &Row, k: &str) -> Option<String> {
    r.get(k).and_then(Value::as_str).map(str::to_owned)
}
