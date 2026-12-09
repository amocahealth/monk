---
title: "Phase 9: Long-term memory in Neo4j (PLAN.md phase 2)"
status: completed
priority: P2
effort: "4d"
dependencies: [3, 6]
---

# Phase 9: Long-term memory in Neo4j (PLAN.md phase 2)

## Goal

Curated knowledge from one or more vaults is promoted into a local Neo4j,
with provenance, and can be recalled read-only across vaults.

## PLAN.md items covered

All eight phase 2 items: the `monk-memory` crate, provenance, `monk promote`,
promotion scopes, archive-not-delete, `monk recall`, cross-vault entity merge,
and the docs cookbook.

## Context

- [ADR 0003](../../docs/adr/0003-neo4j-for-long-term-memory.md), [docs/storage-tiers.md](../../docs/storage-tiers.md), `docker-compose.yml`, `.env.example`.
- Promotion uses `relate push` (merge key = uniqueness constraint). Every label
  promoted needs a constraint in `schema.rs` (CLAUDE.md rule).
- Depends on phase 3 (types become promotable labels) and phase 6
  (Block/File nodes may be promoted by scope).
- Docker is available locally. The end-to-end test uses `docker compose up neo4j`
  and is skipped, with a printed `skipping:`, when Docker or `NEO4J_URI` is absent.

## Files

- Create: `crates/monk-memory/` (`lib.rs`, `env.rs`, `promote.rs`, `recall.rs`, `error.rs`), `[lints] workspace = true`
- Modify: `Cargo.toml` (`[workspace.dependencies]`: a Bolt client such as `neo4rs` for recall/health; push stays `relate push`)
- Modify: `crates/monk-core/src/config.rs` (`[memory]` scopes: tags, folders, ids, saved queries)
- Modify: `crates/monk-cli/src/main.rs` (`promote`, `recall`, `memory status`)
- Modify: `crates/monk-graph/src/schema.rs` + `docs/data-model.md` (provenance properties, `Entity.key` constraint)
- Docs: `docs/cli.md`, README table, `docs/configuration.md`, new `docs/memory.md` (cookbook, Browser/Bloom tips)

## Steps

1. Scout: `relate push --help` (flags `--merge-key`, `--updated-at`, `--dry-run`), the current constraint list, and `.env.example`.
2. `monk-memory::env`: load `NEO4J_URI/USER/PASSWORD` from env or `.env`. Refuse non-loopback URIs unless `[memory] allow_remote = true`.
3. Health check: `RETURN 1` over Bolt, plus `monk doctor` integration.
4. Scope resolution: tag, folder, ids and saved query → the note-id set, all through `params!`.
5. `monk promote <scope>`: build the subgraph → `relate push --dry-run` → print the report → confirm (`--yes` to skip) → push with provenance (`vault`, `source_id`, `promoted_at`, `updated_at`).
6. Archive: notes in Neo4j whose source is gone get `archived_at` and are never deleted.
7. `monk recall <cypher>`: read-only session (`AccessMode::Read`), timeout, row cap.
8. Cross-vault merge: `Entity.key` merge key. Two vaults that promote the same key meet on one node.
9. Docs cookbook.

## Tests

- Unit: scope → ids, provenance map, URI guard.
- End to end (Docker): two copies of `examples/vault` with different vault ids promote → one recall query returns rows from both, each with `vault` + `source_id`. Delete a note, re-promote → `archived_at` is set and the node is still present.

## Success criteria

- PLAN.md phase 2 exit criterion shown with the two-vault test.
- No note body is promoted unless the scope says so (privacy risk row).

## Risks

- `relate push` flag drift → pin with the end-to-end test.
- Neo4j auth defaults → `.env.example` only, never committed secrets.

## Todo

- [x] Scout relate push and the compose setup
- [x] monk-memory crate: env, health, errors
- [x] Config `[memory]` scopes
- [x] monk promote (dry run, confirm, push, provenance)
- [x] Archive instead of delete
- [x] monk recall (read-only)
- [x] Cross-vault Entity.key merge
- [x] Docs: memory.md, cli.md, configuration.md, data-model.md, README
- [x] Tick PLAN.md phase 2

## Outcome

Built 2026-12-08. Deviations from the steps above, and why:

- **No Bolt client.** Health and recall use Neo4j's HTTP Query API v2
  (`reqwest`, already the transport `relate push` uses). One fewer
  dependency, and read mode is enforced by the server
  (`Neo.ClientError.Statement.AccessMode`).
- **Staging store, not the harness graph.** The selection is written in
  long-term shape (`Note.key = <vault>:<id>`) to a scratch Relate store under
  `.monk/`, then pushed. Harness keys are per-vault and would collide.
  No harness `schema.rs` change was needed; the constraints live in
  `monk-memory/src/promote.rs` and `docs/data-model.md`.
- **`--apply`, not `--yes`.** The repo's convention for writes is a dry run
  by default; the dry run includes `relate push --dry-run`'s plan.
- **Neo4j 2026.x required.** `relate push` (1.5.0) writes with
  `application/vnd.neo4j.query.v1.2`; 5.26 and 2025.11 answer 415.
  `docker-compose.yml` is pinned to `neo4j:2026.10-community`.
- **Stale links.** `relate push` never deletes, so every relationship
  carries the run's `promoted_at` and a promotion deletes the pushed notes'
  older ones. Notes themselves are only ever archived.

Evidence: `cargo test` with `MONK_TEST_NEO4J_ENV` set ran
`two_vaults_meet_in_long_term_memory` against `neo4j:2026-community`
(2026.10.2); by hand, two copies of `examples/vault` (`e2e-work`,
`e2e-home`) promoted, `People/Frank Herbert` from both met on
`person:frank herbert`, a trashed note got `archived_at`, `CREATE` in
`monk recall` was refused, and a non-loopback `NEO4J_HTTP_URI` was refused.
