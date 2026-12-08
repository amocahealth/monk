//! The harness graph schema. docs/data-model.md is the prose version; keep
//! the two in step.
//!
//! ```text
//! (:Note {id, path, title, tags, aliases, body, frontmatter, hash, word_count, indexed_at})
//! (:Tag {name})
//! (:Missing {name})            // a [[link]] target with no note yet
//! (:Note)-[:LINKS_TO {kind, heading, alias}]->(:Note|:Missing)
//! (:Note)-[:TAGGED]->(:Tag)
//! ```
//!
//! The uniqueness constraints double as merge keys for `relate push` into
//! Neo4j, so every label that may be promoted must have one.

use crate::{GraphError, Params, Relate};

pub const STATEMENTS: &[&str] = &[
    "CREATE CONSTRAINT note_id IF NOT EXISTS FOR (n:Note) REQUIRE n.id IS UNIQUE",
    "CREATE CONSTRAINT tag_name IF NOT EXISTS FOR (t:Tag) REQUIRE t.name IS UNIQUE",
    "CREATE CONSTRAINT missing_name IF NOT EXISTS FOR (m:Missing) REQUIRE m.name IS UNIQUE",
    "CREATE INDEX note_title IF NOT EXISTS FOR (n:Note) ON (n.title)",
    "CREATE FULLTEXT INDEX note_text IF NOT EXISTS FOR (n:Note) ON EACH [n.title, n.body]",
];

/// Create constraints and indexes. Idempotent. A sync does this in its own
/// transaction; call this to set up a store before anything is synced.
pub fn ensure(relate: &Relate) -> Result<(), GraphError> {
    relate.transaction(STATEMENTS, &Params::new())
}
