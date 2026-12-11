//! Ontology ids for concepts and fields (docs/research.md, Bridges):
//! Wikidata items and MeSH descriptors, so one concept named differently
//! in two fields or vaults shares an id, and long-term memory keys it by
//! that id (`wikidata:Q35831`).
//!
//! Network, through [`Fetch`]: only the search term (a concept's title) is
//! sent, to wikidata.org and id.nlm.nih.gov. Called from a button or
//! `monk concepts lookup`; answers are cached by the caller.

use monk_core::ident::IdKind;
use serde_json::Value;

use crate::ResearchError;
use crate::fetch::{Fetch, encode};
use crate::lookup::get_json;

const JSON: &str = "application/json";

/// Where a candidate came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A Wikidata item (and the MeSH id it records, if any).
    Wikidata,
    /// A MeSH descriptor Wikidata did not name.
    Mesh,
}

/// One thing a term may mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Where it came from.
    pub origin: Origin,
    /// Its label.
    pub label: String,
    /// Wikidata's one-line description.
    pub description: Option<String>,
    /// Wikidata item id, `Q35831`.
    pub wikidata: Option<String>,
    /// MeSH descriptor id, `D012890`.
    pub mesh: Option<String>,
}

/// How many candidates each service is asked for.
const LIMIT: usize = 7;

/// Search Wikidata and MeSH for `term`: Wikidata items first (with their
/// MeSH id, property P486), then MeSH descriptors no item names.
pub fn search(fetch: &dyn Fetch, term: &str) -> Result<Vec<Candidate>, ResearchError> {
    let term = term.trim();
    if term.is_empty() {
        return Err(ResearchError::Invalid("nothing to look up".into()));
    }
    let mut out = wikidata(fetch, term)?;
    // MeSH is a bonus: a failure there leaves Wikidata's answer.
    if let Ok(found) = mesh(fetch, term) {
        for m in found {
            if !out.iter().any(|c| c.mesh == m.mesh) {
                out.push(m);
            }
        }
    }
    Ok(out)
}

/// Wikidata items for `term`, each with its MeSH id when it has one.
pub fn wikidata(fetch: &dyn Fetch, term: &str) -> Result<Vec<Candidate>, ResearchError> {
    let url = format!(
        "https://www.wikidata.org/w/api.php?action=wbsearchentities&format=json&language=en&type=item&limit={LIMIT}&search={}",
        encode(term, "")
    );
    let v = get_json(fetch, &url, JSON, &format!("Wikidata search {term:?}"))?;
    let mut out: Vec<Candidate> = v
        .get("search")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|hit| {
            let id = IdKind::Wikidata.normalize(hit.get("id")?.as_str()?)?;
            Some(Candidate {
                origin: Origin::Wikidata,
                label: hit
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or(&id)
                    .to_owned(),
                description: hit
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                wikidata: Some(id),
                mesh: None,
            })
        })
        .collect();
    if out.is_empty() {
        return Ok(out);
    }
    let ids: Vec<&str> = out.iter().filter_map(|c| c.wikidata.as_deref()).collect();
    let url = format!(
        "https://www.wikidata.org/w/api.php?action=wbgetentities&format=json&props=claims&ids={}",
        encode(&ids.join("|"), "")
    );
    // The MeSH ids are extra: without them the items still stand.
    if let Ok(v) = get_json(fetch, &url, JSON, "Wikidata items") {
        for c in &mut out {
            let Some(id) = c.wikidata.as_deref() else {
                continue;
            };
            c.mesh = v
                .pointer(&format!(
                    "/entities/{id}/claims/P486/0/mainsnak/datavalue/value"
                ))
                .and_then(Value::as_str)
                .and_then(|m| IdKind::Mesh.normalize(m));
        }
    }
    Ok(out)
}

/// MeSH descriptors whose label contains `term`.
pub fn mesh(fetch: &dyn Fetch, term: &str) -> Result<Vec<Candidate>, ResearchError> {
    let url = format!(
        "https://id.nlm.nih.gov/mesh/lookup/descriptor?match=contains&limit={LIMIT}&label={}",
        encode(term, "")
    );
    let v = get_json(fetch, &url, JSON, &format!("MeSH search {term:?}"))?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|hit| {
            let resource = hit.get("resource")?.as_str()?;
            let id = IdKind::Mesh.normalize(resource.rsplit('/').next()?)?;
            Some(Candidate {
                origin: Origin::Mesh,
                label: hit.get("label")?.as_str()?.to_owned(),
                description: None,
                wikidata: None,
                mesh: Some(id),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::Canned;

    #[test]
    fn wikidata_items_carry_their_mesh_ids_then_mesh_adds_the_rest() {
        let fetch = Canned::new()
            .with(
                "https://www.wikidata.org/w/api.php?action=wbsearchentities&format=json&language=en&type=item&limit=7&search=sleep",
                r#"{"search": [
                    {"id": "Q35831", "label": "sleep", "description": "natural state of rest"},
                    {"id": "Q7539603", "label": "Sleep", "description": "album"}
                ]}"#,
            )
            .with(
                "https://www.wikidata.org/w/api.php?action=wbgetentities&format=json&props=claims&ids=Q35831%7CQ7539603",
                r#"{"entities": {
                    "Q35831": {"claims": {"P486": [{"mainsnak": {"datavalue": {"value": "D012890"}}}]}},
                    "Q7539603": {"claims": {}}
                }}"#,
            )
            .with(
                "https://id.nlm.nih.gov/mesh/lookup/descriptor?match=contains&limit=7&label=sleep",
                r#"[
                    {"resource": "http://id.nlm.nih.gov/mesh/D012890", "label": "Sleep"},
                    {"resource": "http://id.nlm.nih.gov/mesh/D012892", "label": "Sleep Deprivation"}
                ]"#,
            );
        let found = search(&fetch, " sleep ").unwrap();
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].wikidata.as_deref(), Some("Q35831"));
        assert_eq!(found[0].mesh.as_deref(), Some("D012890"));
        assert_eq!(found[1].mesh, None);
        assert_eq!(found[2].origin, Origin::Mesh);
        assert_eq!(found[2].label, "Sleep Deprivation");
        // Only the term went out.
        assert!(
            fetch
                .asked()
                .iter()
                .all(|u| u.contains("sleep") || u.contains("ids="))
        );
    }

    #[test]
    fn an_empty_term_asks_nothing() {
        let fetch = Canned::new();
        assert!(search(&fetch, "  ").is_err());
        assert!(fetch.asked().is_empty());
    }
}
