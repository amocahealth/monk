//! Read queries used by the CLI and, later, exposed as agent tools.

use serde_json::Value;

use crate::{GraphError, Relate, Row, params};

/// A note's neighbourhood: what it links to and what links to it.
#[derive(Debug, Default)]
pub struct Links {
    /// `(id or missing name, exists)`
    pub outgoing: Vec<(String, bool)>,
    pub backlinks: Vec<String>,
}

/// Find a note id by exact id, then title or file name, case-insensitive.
pub fn find_note(relate: &Relate, name: &str) -> Result<Option<String>, GraphError> {
    let rows = relate.query(
        "MATCH (n:Note)
         WHERE toLower(n.id) = toLower($name) OR toLower(n.title) = toLower($name)
            OR toLower(n.id) ENDS WITH '/' + toLower($name)
         RETURN n.id AS id ORDER BY size(n.id) LIMIT 1",
        &params! { "name" => name },
    )?;
    Ok(rows.first().and_then(|r| str_field(r, "id")))
}

pub fn links(relate: &Relate, id: &str) -> Result<Links, GraphError> {
    let p = params! { "id" => id };
    let outgoing = relate
        .query(
            "MATCH (:Note {id: $id})-[:LINKS_TO]->(t)
             RETURN DISTINCT coalesce(t.id, t.name) AS target, t:Note AS exists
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
    Ok(Links {
        outgoing,
        backlinks,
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
