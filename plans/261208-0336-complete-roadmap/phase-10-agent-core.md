---
title: "Phase 10: The agent core (PLAN.md phase 3, part 1)"
status: completed
priority: P2
effort: "6d"
dependencies: [2, 3, 4, 5, 6, 7]
---

# Phase 10: The agent core (PLAN.md phase 3, part 1)

## Goal

`monk ask` and `monk chat` answer from the vault with citations. The agent
reads freely, and every write goes through a terminal approval that produces
a reviewed patch (ADR 0005).

## PLAN.md items covered

- `monk-agent` crate (client, SSE, typed errors, retries)
- Request shape
- Credentials
- Read tools
- Write tools behind approval
- Approval UX
- `monk ask`/`monk chat` with `Session` nodes
- Working memory (`Entity`, `Observation`, `MENTIONS`)

## Decisions first

- **ADR 0013, working-memory storage:** the same Relate store under separate
  labels (the current default) vs a separate store. Decide from the one-writer
  limit and the rebuild rule (the vault projection must stay rebuildable;
  working memory is not part of it, so it must survive `monk index`).
- Read [docs/agent.md](../../docs/agent.md) and load the `claude-api` skill
  before writing any request code. API details drift.

## Context

- CLAUDE.md:
  - raw `reqwest` to `/v1/messages`, no OpenAI shim
  - `claude-opus-5-5`, adaptive thinking (no `budget_tokens`), explicit `output_config.effort`
  - streaming
  - `strict` tools with `tool_choice: auto`
  - handle `stop_reason: "refusal"`
  - prompt caching
- No API key on this machine. Every test runs against a local mock
  `/v1/messages` server (a test-only `tokio` listener replaying recorded SSE
  fixtures). The live smoke test is `#[ignore]`d and runs only with
  `ANTHROPIC_API_KEY` set.
- Write tools call the phase 1.5 functions (`apply_patch`, `apply_op`, `monk new`), never `std::fs`.

## Files

- Create: `docs/adr/0013-working-memory-storage.md`, `crates/monk-agent/` (`client.rs` SSE + retries, `request.rs`, `tools/{read,write}.rs`, `approval.rs`, `session.rs`, `memory.rs`, `error.rs`)
- Modify: `crates/monk-graph/src/schema.rs` + `docs/data-model.md` (`Session`, `Entity`, `Observation`, `MENTIONS`, provenance edges)
- Modify: `crates/monk-cli/src/main.rs` (`ask`, `chat`)
- Modify: `crates/monk-core/src/config.rs` (`[agent]` model, effort, row caps)
- Docs: `docs/agent.md`, `docs/cli.md`, README, `docs/configuration.md`

## Steps

1. Write ADR 0013. Update `docs/adr/README.md` and PLAN.md open questions.
2. Credentials: `ANTHROPIC_API_KEY` → `ANTHROPIC_AUTH_TOKEN` → `ant auth print-credentials`. The key is never logged.
3. Client: SSE parser (all event types, including thinking and tool_use deltas), retries on 429/529/5xx with backoff plus `retry-after`, typed errors, refusal handling.
4. Read tools:
   - `search_notes`
   - `read_note`
   - `note_links`
   - `graph_query` (`Relate::read_only()`, timeout, row cap)
5. Write tools return *proposals*, not effects:
   - `propose_edit` (unified diff → `Patch`)
   - `create_note`
   - `remember` (working memory)
6. Approval UX: diff view; approve / edit (`$EDITOR`) / reject with a reason; an approval record in `.monk/agent/approvals.jsonl`.
7. `monk ask` (one-shot) and `monk chat` (REPL). Transcripts are saved as `Session` nodes and a JSONL file.
8. Working memory nodes with provenance to notes, keyed by `NoteId` so they survive renames.

## Tests

- Mock server:
  - streaming text
  - a tool-use round trip
  - refusal
  - 429 then success
  - a malformed SSE line
- Approval: a rejected proposal changes no file (hash check). An approved one writes through `apply_patch` and leaves a history snapshot.
- `graph_query` refuses a write statement (read-only handle).

## Success criteria

- No file changes without an approval record: an end-to-end test over the mock.
- The "answered with citations" exit criterion is recorded as **pending a key**,
  with the exact command (`ANTHROPIC_API_KEY=… monk ask "…"`).

## Risks

- Prompt injection from notes. Notes are passed as data in tool results, and
  write tools stay behind approval.
- API shape drift. Load the `claude-api` skill; the fixtures are recorded from
  the documented shapes.

## Todo

- [x] ADR 0013 working memory
- [x] Credentials chain
- [x] SSE client, retries, refusal
- [x] Read tools
- [x] Write proposals + approval UX + approval log
- [x] monk ask / monk chat, Session nodes
- [x] Working memory schema + remember
- [x] Mock-server tests; ignored live smoke test
- [x] Docs + PLAN.md ticks

## Outcome

Built 2026-12-08: `crates/monk-agent`, `monk ask`, `monk chat`, ADR 0013,
`crates/monk-graph/src/working.rs`, `monk_vault::diff::apply_unified`.

Deviations, and why:

- **No tokio.** The mock is a `std::net` listener on a thread replaying SSE
  fixtures (`tests/mock.rs`); the client is `reqwest::blocking`, like the
  rest of the workspace. Nothing here needs an async runtime.
- **`search_notes` uses `monk search`'s evaluator over the files**, not the
  graph's full-text index, so the agent sees the same results and operator
  syntax the user does.
- **`graph_query`/`recall` take `params_json` (a JSON string)**: strict tool
  schemas need `additionalProperties: false` on every object, which an open
  parameter map cannot have.
- **Working-memory logs.** ADR 0013 adds `.monk/agent/memory.jsonl` and
  session files that `monk index` replays into a graph that lost them, so
  the rebuild rule holds for the whole store.
- **`approve all for this session`** (in the earlier design) is not built;
  `[agent] confirm_writes = false` covers `remember`, and file edits always
  ask.

Evidence: `cargo test` (mock API + real Relate): request shape (version
header, beta, adaptive thinking, effort, strict tools with every property
required, caching, `fallbacks`), streamed text, thinking echoed with its
signature, `INVALID_JSON` results, read-only `graph_query`, refusal with no
tools run, 429 and mid-stream `overloaded_error` retried, a 400 not retried,
a malformed stream failing, and rejected / approved writes with their
approval records and history snapshot. By hand: `monk ask` on a copy of
`examples/vault` against a local mock (`ANTHROPIC_BASE_URL`), once without a
terminal (proposal rejected and logged, no file) and once through a pty
(approved, note created, logged first).

Pending a credential (none on this machine): the live exit criterion,
`cargo test -p monk-agent --test live -- --ignored` after `ant auth login`
or with `ANTHROPIC_API_KEY`. The `strict` + `eager_input_streaming`
combination is untested against the live API for the same reason.
