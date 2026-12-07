# 0003. Neo4j is the long-term memory

- Status: Accepted
- Date: 2026-12-07

## Context

A vault's harness graph is noisy and scoped to one vault. People also want
memory that spans vaults (work and personal) and years: who, what and when,
with provenance. That store must be durable, inspectable with mature tools, and
able to grow large.

## Decision

Use a local Neo4j server (Docker, `127.0.0.1` only) as optional long-term
memory. Knowledge reaches it only by **promotion**: a scoped, approved
`relate push` from the harness graph, merged on uniqueness constraints, with
`vault`/`source_id`/`promoted_at` provenance. Monk never deletes in Neo4j
automatically; gone sources are marked `archived`.

## Consequences

- Neo4j is optional: everything else works without it.
- Same query language across tiers; Neo4j Browser and Bloom work for exploring.
- Promotion policy (what is worth keeping) becomes a product question; the agent
  proposes and you approve.
- Requires a running server and credentials; `monk doctor` checks it.
