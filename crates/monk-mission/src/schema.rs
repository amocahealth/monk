//! The mission store's schema. docs/missions.md and docs/data-model.md are
//! the prose; `schema.cypher` is the same file as the `mission-core` pack's
//! in `examples/relate/` (a test keeps them equal).
//!
//! ```text
//! (:Pack {...})                      the packs a mission was seeded from
//! (:Mission {key: 'mission:<id>', id, title, template, template_toml, goal,
//!            status, synopsis, budget_tokens, used_tokens, plan_approved_at,
//!            embed_model, embed_dim, created_at})
//! (:Role {key: 'role:<name>', name, prompt, tools, effort})
//! (:Task {key: 'task:<slug>', title, kind, role, brief, order, status, root,
//!         round, revises, attempts, error, tokens, session, started_at,
//!         finished_at, created_by})
//!         status: planned | running | done | failed | cancelled
//! (:Artifact {key: 'artifact:<task slug>/v<n>', kind, title, body, summary,
//!             words, version, root, task, at, embedding, queued_path})
//! (:Entity {key: '<kind>:<slug>', kind, name, aliases, description})
//! (:Fact {key: 'fact:<hash>', text, status: active | retracted, at, task,
//!         embedding})
//! (:Issue {key: 'issue:<hash>', text, severity: minor | major,
//!          status: open | resolved, task, at})
//! (:Decision {key: 'decision:<hash>', text, at})
//! (:Task)-[:DEPENDS_ON]->(:Task)       (:Task)-[:FOLLOWS_UP]->(:Task)
//! (:Task)-[:PRODUCED]->(:Artifact)     (:Artifact)-[:REVISES]->(:Artifact)
//! (:Artifact)-[:MENTIONS]->(:Entity)   (:Fact)-[:ABOUT]->(:Entity)
//! (:Fact)-[:FROM]->(:Artifact)         (:Issue)-[:ON]->(:Artifact)
//! (:Task)-[:RESOLVES]->(:Issue)
//! ```
//!
//! Every label is keyed, so a mission store is a pack: it composes like
//! any other (`monk mission pack`).

use monk_graph::pack::{self, PACK_CONSTRAINT};
use monk_graph::{GraphError, Params, Relate, params};

/// The mission labels' constraints and indexes, as Cypher.
pub const SCHEMA: &str = include_str!("schema.cypher");

/// [`SCHEMA`], one statement each, with the `:Pack` constraint first.
pub fn statements() -> Vec<String> {
    let mut out = vec![PACK_CONSTRAINT.to_owned()];
    out.extend(pack::split_statements(SCHEMA).unwrap_or_default());
    out
}

/// Create the constraints and indexes, and the two vector indexes when an
/// embedder of `dim` numbers is in use. Idempotent.
pub fn ensure(relate: &Relate, dim: Option<usize>) -> Result<(), GraphError> {
    let stmts = statements();
    let refs: Vec<&str> = stmts.iter().map(String::as_str).collect();
    relate.transaction(&refs, &Params::new())?;
    if let Some(dim) = dim {
        relate.transaction(
            &[
                "CREATE VECTOR INDEX fact_embedding IF NOT EXISTS FOR (f:Fact) ON (f.embedding) \
                 OPTIONS {indexConfig: {`vector.dimensions`: $dim, `vector.similarity_function`: 'cosine'}}",
                "CREATE VECTOR INDEX artifact_embedding IF NOT EXISTS FOR (a:Artifact) ON (a.embedding) \
                 OPTIONS {indexConfig: {`vector.dimensions`: $dim, `vector.similarity_function`: 'cosine'}}",
            ],
            &params! { "dim" => dim },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_is_the_mission_core_pack() {
        let pack = include_str!("../../../examples/relate/mission-core/schema.cypher");
        assert_eq!(
            SCHEMA, pack,
            "keep src/schema.cypher and the mission-core pack equal"
        );
        let s = statements();
        assert!(s.len() > 10);
        assert!(s.iter().all(|x| x.contains("IF NOT EXISTS")));
    }
}
