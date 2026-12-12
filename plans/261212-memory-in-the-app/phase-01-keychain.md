---
phase: 1
title: "Backup password in the keychain"
status: pending
priority: P2
effort: "1d"
dependencies: []
---

# Phase 1: Backup password in the keychain

## Goal

The Neo4j backup's password can live in the OS keychain, as API keys do.
The env file keeps working, and still holds the URI and user.

## Current state (audit 2026-12-12)

- `monk_memory::env::Neo4jEnv::load` reads `NEO4J_URI`, `NEO4J_USER` and
  `NEO4J_PASSWORD` from a dotenv file (`monk-memory/src/env.rs:21,66`):
  `<data dir>/memory/neo4j.env` or `<vault>/.monk/neo4j.env`.
- The keychain helpers are `monk_agent::keychain` (`get`, `set`, `delete`,
  `account`; service `com.amoca.monk`, ADR 0024). But `monk-agent` depends
  on `monk-memory`, so `monk-memory` cannot use them without a cycle.

## Steps

1. Move the keychain helpers down to a module both crates can use:
   `monk_core::keychain`, behind a `keychain` feature so `monk-core` stays
   light by default.
   - `monk-agent` re-exports it.
   - Account names stay as they are, so no migration is needed.
2. `Neo4jEnv::load` looks up the password in this order: `NEO4J_PASSWORD`
   in the environment, then the env file, then the keychain account
   `neo4j-backup` (keyed by the URI's host, so two backups can coexist).
3. `monk memory login [--uri URI] [--user U]` reads the password from the
   terminal and stores it in the keychain. It writes the URI and user to
   the env file, without the password.
4. `monk doctor` and `monk memory status` say where the password comes from,
   as the agent's credentials do.
5. Docs: `memory.md` (Back up to Neo4j), `configuration.md`, `cli.md`,
   `commands.md`.

## Tests

- The lookup order, with a fake keychain (the keyring mock builder) in unit
  tests.
- The env file still works on its own (the existing tests unchanged).

## Success criteria

- [ ] PLAN.md "The backup password in the OS keychain" ticked
