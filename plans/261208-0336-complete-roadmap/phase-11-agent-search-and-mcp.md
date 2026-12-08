---
title: "Phase 11: Semantic search, link suggestions, MCP, evals (PLAN.md phase 3, part 2)"
status: todo
priority: P2
effort: "5d"
dependencies: [10]
---

# Phase 11: Semantic search, link suggestions, MCP, evals (PLAN.md phase 3, part 2)

## Goal

Notes are searchable by meaning. The agent proposes links you review in bulk.
Other agents (Claude Code included) use Monk's tools over MCP. A fixed eval
set guards prompt and model changes.

## PLAN.md items covered

- Semantic search (`Chunk` + vector index)
- Link suggestions (`SUGGESTED_LINK`)
- `monk mcp`
- Evals

## Decisions first

- **ADR 0012, embedding provider:** a local model (fastembed/ONNX, offline,
  matching "local means local") vs an API. Recommendation to verify: local by
  default, because no API key is needed and note bodies stay on the machine.
  Record model size, dimension, licence and CPU cost on the example vault.
- Scout the `relate` skill's vector-search reference for the index DDL and query syntax.

## Files

- Create: `docs/adr/0012-embedding-provider.md`, `crates/monk-graph/src/embed.rs` (or `crates/monk-embed/` if the model dependency is heavy), `crates/monk-agent/src/mcp.rs`, `crates/monk-agent/evals/` (questions + expected citations)
- Modify: `schema.rs` + `docs/data-model.md` (`Chunk`, `HAS_CHUNK`, vector index, `SUGGESTED_LINK {score, status}`)
- Modify: CLI: `search --semantic`, `suggest-links [--apply]`, `mcp`, `eval`
- Docs: `docs/agent.md`, `docs/cli.md`, README

## Steps

1. ADR 0012 (benchmark two candidates on the example vault).
2. Chunking by heading/paragraph, hash-skipped like notes. Embeddings are stored on `Chunk`; the vector index is created in schema.
3. `monk search --semantic` plus a `semantic_search` agent tool.
4. Link suggestions: nearest neighbours not already linked → `SUGGESTED_LINK`. `monk suggest-links` lists them, and `--apply` turns the chosen ones into reviewed patches.
5. `monk mcp`: stdio MCP server exposing the read tools freely. Write tools return proposals that must be approved in Monk (no silent writes over MCP).
6. Evals: about 15 questions over `examples/vault` with expected cited paths. The scorer checks citations. Live runs need a key; the harness itself is tested over the mock server.

## Tests

- Chunking is deterministic. A re-index with no change re-embeds nothing.
- The vector query returns the planted near-duplicate first.
- MCP: initialize, tools/list, tools/call over stdio in a test.
- The eval scorer is unit-tested.

## Success criteria

- `monk search --semantic` works offline with no key (if ADR 0012 picks a local model).
- `monk mcp` is usable from Claude Code (documented config snippet).
- Live eval scores are recorded only when a key is available. Otherwise
  "pending key" is recorded with the command.

## Todo

- [ ] ADR 0012 embedding provider
- [ ] Chunk nodes + vector index
- [ ] monk search --semantic + agent tool
- [ ] SUGGESTED_LINK + monk suggest-links
- [ ] monk mcp
- [ ] Eval set + scorer
- [ ] Docs + PLAN.md ticks
