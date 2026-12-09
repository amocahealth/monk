---
title: "Phase 11: Semantic search, link suggestions, MCP, evals (PLAN.md phase 3, part 2)"
status: completed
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

- [x] ADR 0012 embedding provider
- [x] Chunk nodes + vector index
- [x] monk search --semantic + agent tool
- [x] SUGGESTED_LINK + monk suggest-links
- [x] monk mcp
- [x] Eval set + scorer
- [x] Docs + PLAN.md ticks

## Outcome

Built 2026-12-08: ADR 0012, `crates/monk-embed` (chunker, hashed embedder,
Model2Vec loader, pinned fetch), `crates/monk-graph/src/semantic.rs`,
`monk model fetch|status`, `monk search --semantic`, `monk suggest-links`,
the agent's `semantic_search`, `monk mcp` with `monk proposals [review]`,
`monk eval` with `crates/monk-agent/evals/questions.json`.

Deviations, and why:

- **Model2Vec, not fastembed/ONNX.** `potion-base-8M` loads in about 100 ms,
  embeds the example vault in 4 ms, is MIT, and builds as pure Rust; `ort`
  downloads a native runtime at build time. Numbers in ADR 0012. The
  second candidate benchmarked is the built-in hashed embedder, which tests
  use and users can pick (`[embed] model = "hash"`).
- **The model is pinned by BLAKE3 digests**, checked on fetch and on every
  load, instead of trusting the Hub's ETags; `blake3` was already a
  dependency.
- **Suggestions compare notes by their mean chunk vector**, not chunk by
  chunk: one pass over n notes instead of all chunk pairs, and a note's
  overall subject is what a link is about.
- **MCP is dual-era.** The 2026-07-28 revision dropped `initialize`; Claude
  Code and most clients in use still send it. The server answers both
  (`server/discover`, per-request `_meta`, `UnsupportedProtocolVersion`
  -32022; and the `initialize` handshake for 2025-11-25 and earlier).
- **MCP writes are queued, not approved in the server.** A stdio server has
  no terminal of its own. The queue stores the tool call, and `monk
  proposals review` rebuilds the proposal against the vault as it is then,
  so what is approved is what is written, through the same log-then-write
  path as chat.
- **Templates are not embedded** (`[app] templates`): they are scaffolding,
  and showed up as suggestions in the first e2e run.

Verified: `cargo fmt`, `clippy -D warnings`, `cargo test` (real `relate`);
`crates/monk-embed/tests/model.rs` with the real model; e2e on a copy of
`examples/vault`: `monk model fetch` into a scratch cache (3 files, then
"already there and intact"), `monk index` embedding 16 chunks then 0,
semantic search ranking Dune first for "science fiction about deserts",
suggest-links pick (dry run, then `--apply` with a history snapshot) and
dismiss, `monk mcp` over real stdio (legacy handshake, `semantic_search`, a
rejected bad diff, a queued `create_note` with no file written), `monk
proposals review` approving it through a pty, and `monk eval` against a mock
API (the agent's `create_note` rejected and logged, nothing written).

Pending: live eval scores need Claude credentials (`ant auth login` or
`ANTHROPIC_API_KEY`, then `monk eval` on a copy of `examples/vault`).
