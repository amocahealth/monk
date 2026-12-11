//! `monk recall`: a read-only query against long-term memory: the memory
//! store, or (`--neo4j`) its Neo4j backup.

use monk_graph::{Params, Relate, Row};
use serde_json::Value;

use crate::{MemoryError, QueryApi};

/// What a recall returns: at most `limit` rows, and whether there were more.
#[derive(Debug, Clone, PartialEq)]
pub struct Recalled {
    /// The rows kept, column name to value, in the query's column order.
    pub rows: Vec<Row>,
    /// Whether rows past `limit` were dropped.
    pub truncated: bool,
}

impl Recalled {
    fn cut(mut rows: Vec<Row>, limit: usize) -> Recalled {
        let truncated = rows.len() > limit;
        rows.truncate(limit);
        Recalled { rows, truncated }
    }
}

/// Run `cypher` on the memory store through `relate`, which must be a
/// read-only handle ([`crate::MemoryStore::reader`]): Relate then refuses
/// any write. Keep at most `limit` rows.
pub fn recall(
    relate: &Relate,
    cypher: &str,
    params: &Params,
    limit: usize,
) -> Result<Recalled, MemoryError> {
    Ok(Recalled::cut(relate.query(cypher, params)?, limit))
}

/// Run `cypher` on the Neo4j backup in a read session (Neo4j refuses
/// writes in it); keep at most `limit` rows.
pub fn recall_remote(
    api: &QueryApi,
    cypher: &str,
    params: &Value,
    limit: usize,
) -> Result<Recalled, MemoryError> {
    let rows = api.run(cypher, params, true)?;
    let rows = rows
        .values
        .into_iter()
        .map(|row| rows.fields.iter().cloned().zip(row).collect())
        .collect();
    Ok(Recalled::cut(rows, limit))
}
