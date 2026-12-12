---
phase: 4
title: "Check against a real Neo4j"
status: pending
priority: P1
effort: "1d"
dependencies: []
---

# Phase 4: Check against a real Neo4j

## Goal

Show phase 2.5's remote exit criterion. With a Neo4j 2026.x, a backup and a
restore into an empty data folder give back the same notes, entities and
links.

## Current state (audit 2026-12-12)

- `crates/monk-memory/tests/memory.rs:219-233` backs up and restores against
  Neo4j when `MONK_TEST_NEO4J_ENV` names a dotenv file. It was not run on
  2026-12-12, because no Neo4j was at hand.
- `docker compose up -d` starts `neo4j:2026.10-community` on `127.0.0.1`
  (loopback, so plaintext is allowed).
- TLS to a remote server has never been exercised.

## Steps

1. **Local:**
   - `docker compose up -d`, then write a scratch env file outside the
     repository.
   - `MONK_TEST_NEO4J_ENV=… cargo test -p monk-memory --test memory`.
   - Record the result. Fix what fails.
2. **By hand:**
   - Two copies of `examples/vault` promote into a scratch data folder
     (`MONK_DATA_DIR`).
   - `monk memory backup --apply`.
   - `monk memory restore --from-neo4j --apply` into a second, empty data
     folder.
   - Compare `monk recall` counts per label and relationship type.
3. **Remote over TLS:** if a TLS Neo4j is available (Aura free tier, or the
   container behind a self-signed certificate), run the same. Otherwise
   record the TLS half as not yet run, with what is needed.
4. **Record:** tick the PLAN.md items with what ran and what did not.

## Success criteria

- [ ] PLAN.md "Backup and restore checked against a real Neo4j 2026.x" ticked, or still open with what blocks it
