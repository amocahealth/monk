//! The harness graph schema. docs/data-model.md is the prose version; keep
//! the two in step.
//!
//! ```text
//! (:Note {id, path, title, tags, aliases, body, frontmatter, hash, props_hash,
//!         word_count, type, base_blocks, callouts, footnotes, highlights,
//!         former_ids, indexed_at, p_<property>...})
//! (:Tag {name})
//! (:Missing {name})            // a [[link]] target with no note yet
//! (:Type {name})               // a note type in use (`type: Book`)
//! (:Date {day})                // a day (`YYYY-MM-DD`) something is on
//! (:Block {id, note_id, block_id, line, text})  // `^id` in a note
//! (:Heading {id, note_id, text, level, line, ordinal})  // `## Goals`; id `<note id>#<text>`
//! (:File {path, name, ext})     // an attachment a note links or embeds
//! (:Task {id, note_id, ordinal, line, text, status, mark, due, scheduled,
//!         start, done, block})
//! (:Note)-[:LINKS_TO {kind, heading, alias, via, order, block, line, section}]->(:Note|:Missing|:File)
//!                                // kind: link | embed | cite (`[@key]`); section: the Heading id the link is under
//! (:Note)-[:REFERS_TO {kind, via, line}]->(:Heading|:Block)  // the exact target of `[[x#Goals]]`, `[[x#^id]]`
//! (:Note)-[:SUPPORTS|OPPOSES|ANSWERS|CITES|USES|PRODUCED|DERIVED_FROM|SAME_AS|IN_FIELD
//!          {via, locator}]->(:Note)  // typed edges (ADR 0030), from relation properties and citations
//! (:Note)-[:HAS_BLOCK]->(:Block)
//! (:Note)-[:HAS_HEADING]->(:Heading)
//! (:Heading)-[:PARENT]->(:Heading)   // the outline: the nearest heading above of a lower level
//! (:Note)-[:TAGGED]->(:Tag)
//! (:Note)-[:OF_TYPE]->(:Type)
//! (:Note)-[:ON_DAY {via}]->(:Date)  // daily note, date property, date link
//! (:Note)-[:HAS_TASK]->(:Task)
//! (:Task)-[:DUE_ON]->(:Date)
//! (:Canvas {path, name, nodes, edges, cards, groups, urls})  // a `.canvas` file
//! (:Canvas)-[:CONTAINS {node, via}]->(:Note|:File|:Missing)   // via: file | link
//! (:Note|:File|:Missing)-[:CANVAS_EDGE {canvas, id, label}]->(:Note|:File|:Missing)
//! (:Meta {key: 'index', version})  // which indexing wrote the graph
//! (:Meta {key: 'canvas', hash})    // what the canvases were when written
//!
//! Semantic search (docs/adr/0012; `semantic.rs`), derived from the vault:
//! (:Chunk {id, note_id, ordinal, heading, text, line, hash, embedding})
//! (:Note)-[:HAS_CHUNK]->(:Chunk)
//! (:Note)-[:SUGGESTED_LINK {score, status, rank}]->(:Note)  // status: open | applied | dismissed
//! (:Meta {key: 'embed', model, dim})  // the model the chunks were embedded with
//! The vector index `chunk_embedding` is created with the model's dimension.
//!
//! Agent working memory (docs/adr/0013; `working.rs`), never written by a sync:
//! (:Session {id, title, model, started_at})
//! (:Entity {key, kind, name})
//! (:Observation {id, text, at, session, note_ids})
//! (:Note)-[:MENTIONS]->(:Entity)
//! (:Observation)-[:ABOUT]->(:Entity)
//! (:Observation)-[:FROM]->(:Note|:Session)
//! ```
//!
//! The uniqueness constraints double as merge keys for `relate push` into
//! Neo4j, so every label that may be promoted must have one.

use crate::{GraphError, Params, Relate};

/// The constraints and indexes of the harness graph, as Cypher.
pub const STATEMENTS: &[&str] = &[
    "CREATE CONSTRAINT note_id IF NOT EXISTS FOR (n:Note) REQUIRE n.id IS UNIQUE",
    "CREATE CONSTRAINT tag_name IF NOT EXISTS FOR (t:Tag) REQUIRE t.name IS UNIQUE",
    "CREATE CONSTRAINT missing_name IF NOT EXISTS FOR (m:Missing) REQUIRE m.name IS UNIQUE",
    "CREATE CONSTRAINT type_name IF NOT EXISTS FOR (y:Type) REQUIRE y.name IS UNIQUE",
    "CREATE CONSTRAINT meta_key IF NOT EXISTS FOR (m:Meta) REQUIRE m.key IS UNIQUE",
    "CREATE CONSTRAINT date_day IF NOT EXISTS FOR (d:Date) REQUIRE d.day IS UNIQUE",
    "CREATE CONSTRAINT task_id IF NOT EXISTS FOR (t:Task) REQUIRE t.id IS UNIQUE",
    "CREATE CONSTRAINT block_id IF NOT EXISTS FOR (b:Block) REQUIRE b.id IS UNIQUE",
    "CREATE CONSTRAINT heading_id IF NOT EXISTS FOR (h:Heading) REQUIRE h.id IS UNIQUE",
    "CREATE CONSTRAINT file_path IF NOT EXISTS FOR (f:File) REQUIRE f.path IS UNIQUE",
    "CREATE CONSTRAINT canvas_path IF NOT EXISTS FOR (c:Canvas) REQUIRE c.path IS UNIQUE",
    "CREATE CONSTRAINT chunk_id IF NOT EXISTS FOR (c:Chunk) REQUIRE c.id IS UNIQUE",
    "CREATE CONSTRAINT session_id IF NOT EXISTS FOR (s:Session) REQUIRE s.id IS UNIQUE",
    "CREATE CONSTRAINT entity_key IF NOT EXISTS FOR (e:Entity) REQUIRE e.key IS UNIQUE",
    "CREATE CONSTRAINT observation_id IF NOT EXISTS FOR (o:Observation) REQUIRE o.id IS UNIQUE",
    "CREATE INDEX note_title IF NOT EXISTS FOR (n:Note) ON (n.title)",
    "CREATE FULLTEXT INDEX note_text IF NOT EXISTS FOR (n:Note) ON EACH [n.title, n.body]",
];

/// Create constraints and indexes. Idempotent. A sync does this in its own
/// transaction; call this to set up a store before anything is synced.
pub fn ensure(relate: &Relate) -> Result<(), GraphError> {
    relate.transaction(STATEMENTS, &Params::new())
}
