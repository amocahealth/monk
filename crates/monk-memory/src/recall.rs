//! `monk recall`: a read-only query against long-term memory.

use serde_json::Value;

use crate::{MemoryError, QueryApi, Rows};

/// What a recall returns: at most `limit` rows, and whether there were more.
#[derive(Debug, Clone, PartialEq)]
pub struct Recalled {
    /// The rows kept.
    pub rows: Rows,
    /// Whether rows past `limit` were dropped.
    pub truncated: bool,
}

/// Run `cypher` in a read session (Neo4j refuses writes in it); keep at
/// most `limit` rows.
pub fn recall(
    api: &QueryApi,
    cypher: &str,
    params: &Value,
    limit: usize,
) -> Result<Recalled, MemoryError> {
    let mut rows = api.run(cypher, params, true)?;
    let truncated = rows.values.len() > limit;
    rows.values.truncate(limit);
    Ok(Recalled { rows, truncated })
}
