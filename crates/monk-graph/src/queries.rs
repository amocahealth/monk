//! Read queries used by the CLI and, later, exposed as agent tools.

use serde_json::Value;

use crate::{GraphError, Relate, Row, params};

/// A note's neighbourhood: what it links to and what links to it.
#[derive(Debug, Default)]
pub struct Links {
    /// `(id or missing name, exists)`; a block link is `id#^block`, and
    /// exists only if the note has that block.
    pub outgoing: Vec<(String, bool)>,
    /// Ids of the notes that link to it, sorted.
    pub backlinks: Vec<String>,
    /// Links that are a frontmatter property's value, by property and then
    /// position (a collection's `items` in order).
    pub by_property: Vec<PropertyLink>,
}

/// A link that is the value of a frontmatter property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyLink {
    /// The property (`author` for `author: "[[Jane]]"`).
    pub via: String,
    /// The link's position in the property's list, from 0; `None` for a
    /// single value.
    pub order: Option<u64>,
    /// Id, or the missing name.
    pub target: String,
    /// Whether the target is a note or file in the vault.
    pub exists: bool,
}

/// Find a note id, case-insensitive, preferring in this order: exact id,
/// title, file name, then a name the note had before it was renamed
/// (`former_ids`, by full id or file name). Ties go to the shortest id.
pub fn find_note(relate: &Relate, name: &str) -> Result<Option<String>, GraphError> {
    let rows = relate.query(
        "WITH toLower($name) AS q
         MATCH (n:Note)
         WITH n, q, [f IN coalesce(n.former_ids, []) | toLower(f)] AS former
         WITH n, CASE
             WHEN toLower(n.id) = q THEN 0
             WHEN toLower(n.title) = q THEN 1
             WHEN toLower(n.id) ENDS WITH '/' + q THEN 2
             WHEN any(f IN former WHERE f = q OR f ENDS WITH '/' + q) THEN 3
           END AS rank
         WHERE rank IS NOT NULL
         RETURN n.id AS id ORDER BY rank, size(n.id), n.id LIMIT 1",
        &params! { "name" => name },
    )?;
    Ok(rows.first().and_then(|r| str_field(r, "id")))
}

/// Every former name of every note: `(former id, current id)`, for fixing
/// links that still use an old name.
pub fn former_names(relate: &Relate) -> Result<Vec<(String, String)>, GraphError> {
    Ok(relate
        .query(
            "MATCH (n:Note) WHERE size(coalesce(n.former_ids, [])) > 0
             UNWIND n.former_ids AS former
             RETURN former, n.id AS current ORDER BY former",
            &params! {},
        )?
        .iter()
        .filter_map(|r| Some((str_field(r, "former")?, str_field(r, "current")?)))
        .collect())
}

/// What note `id` links to and what links to it.
pub fn links(relate: &Relate, id: &str) -> Result<Links, GraphError> {
    let p = params! { "id" => id };
    let outgoing = relate
        .query(
            "MATCH (:Note {id: $id})-[e:LINKS_TO]->(t)
             OPTIONAL MATCH (t)-[:HAS_BLOCK]->(b:Block {block_id: e.block})
             RETURN DISTINCT coalesce(t.id, t.path, t.name)
                      + CASE WHEN e.block IS NULL THEN '' ELSE '#^' + e.block END AS target,
                    t:File OR (t:Note AND (e.block IS NULL OR b IS NOT NULL)) AS exists
             ORDER BY target",
            &p,
        )?
        .iter()
        .filter_map(|r| Some((str_field(r, "target")?, r.get("exists")?.as_bool()?)))
        .collect();
    let backlinks = relate
        .query(
            "MATCH (s:Note)-[:LINKS_TO]->(:Note {id: $id})
             RETURN DISTINCT s.id AS source ORDER BY source",
            &p,
        )?
        .iter()
        .filter_map(|r| str_field(r, "source"))
        .collect();
    let by_property = relate
        .query(
            "MATCH (:Note {id: $id})-[e:LINKS_TO]->(t) WHERE e.via IS NOT NULL
             RETURN e.via AS via, e.order AS ord, coalesce(t.id, t.path, t.name) AS target,
                    t:Note OR t:File AS exists
             ORDER BY via, ord, target",
            &p,
        )?
        .iter()
        .filter_map(|r| {
            Some(PropertyLink {
                via: str_field(r, "via")?,
                order: r.get("ord").and_then(Value::as_u64),
                target: str_field(r, "target")?,
                exists: r.get("exists")?.as_bool()?,
            })
        })
        .collect();
    Ok(Links {
        outgoing,
        backlinks,
        by_property,
    })
}

/// Counts per label and relationship type, for `monk stats`.
pub fn stats(relate: &Relate) -> Result<Row, GraphError> {
    let rows = relate.query(
        "RETURN COUNT { (:Note) } AS notes, COUNT { (:Tag) } AS tags,
                COUNT { (:Missing) } AS missing,
                COUNT { ()-[:LINKS_TO]->(:Note) } AS links,
                COUNT { (:Note)-[:LINKS_TO]->(:Missing) } AS missing_links",
        &params! {},
    )?;
    Ok(rows.into_iter().next().unwrap_or_default())
}

/// Full-text search over titles and bodies.
pub fn search(relate: &Relate, text: &str, limit: u32) -> Result<Vec<(String, f64)>, GraphError> {
    Ok(relate
        .query(
            "CALL db.index.fulltext.queryNodes('note_text', $text) YIELD node, score
             RETURN node.id AS id, score ORDER BY score DESC LIMIT $limit",
            &params! { "text" => text, "limit" => limit },
        )?
        .iter()
        .filter_map(|r| Some((str_field(r, "id")?, r.get("score")?.as_f64()?)))
        .collect())
}

fn str_field(r: &Row, k: &str) -> Option<String> {
    r.get(k).and_then(Value::as_str).map(str::to_owned)
}
