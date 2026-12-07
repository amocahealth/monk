# 0002. Relate (embedded) is the harness graph

- Status: Accepted
- Date: 2026-12-07

## Context

The agent needs a graph it can query cheaply and often: links, tags, entities,
full-text and vector search, and its own working memory. Asking every user to
run a database server for that is too much friction for a notes app. SQLite
with hand-written graph tables would mean reinventing traversal and Cypher.

## Decision

Use [Relate](https://relatedb.ai), an embedded openCypher engine whose store is
a directory, at `<vault>/.monk/graph`. Monk drives it through the `relate` CLI
(JSON params via `--fetch-params`, JSON Lines output, `.begin`/`.commit` scripts
for transactions, `--read-only` snapshots for readers). All of this sits behind
`monk_graph::Relate`, so the transport can change (C ABI `librelate_ffi`, a Rust
crate, or Bolt via `relate serve`) without callers noticing.

## Consequences

- Zero setup beyond installing one binary; the same Cypher as Neo4j.
- One process start per call (about 10–30 ms). Fine for the CLI. The long-running
  app or MCP server should move to the embedded or Bolt transport.
- One writer per store: long-running processes must own writes.
- `relate push` gives an idempotent, constraint-keyed path into Neo4j, which is
  what [0003](0003-neo4j-for-long-term-memory.md) builds on.
- Relate has no published Rust crate yet, which is why Monk shells out.
  Revisit when it ships one.
