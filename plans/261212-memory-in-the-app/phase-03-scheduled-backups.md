---
phase: 3
title: "Scheduled backups, retention, restore from a snapshot"
status: pending
priority: P2
effort: "2d"
dependencies: [2]
---

# Phase 3: Scheduled backups, retention, restore from a snapshot

## Goal

The memory store is curated and cannot be rebuilt, so it gets backed up
without anyone remembering to. Old snapshots are pruned. A snapshot can be
restored as well as a Neo4j backup.

## Current state (audit 2026-12-12)

- **Snapshots:** `monk memory snapshot` writes
  `snapshots/<time>.rl` next to the store (`monk-cli/src/memory.rs:378`).
  Nothing prunes them.
- **Restore:** `monk memory restore --from-neo4j [--apply]` pulls into a
  new store beside the current one and swaps it in on `--apply`. The flag
  is required but never read; it is "the only source for now"
  (`cli.rs:624`, `main.rs:478`).
- **Scheduling:** no backup schedule exists. `monk watch` already runs a
  timer for git auto-commit (`AutoCommit`, `monk-cli/src/share.rs:122`).

## Steps

1. **Config:**
   - `[memory] backup_every_hours = 0` (off). When set, back up to Neo4j if
     configured, else take a snapshot.
   - `[memory] keep_snapshots = 10`.
   - Document both in `configuration.md`.
2. **One scheduler in a library crate** (`monk-memory`, `schedule.rs`):
   `due(last, every) -> bool` and `run()`. `monk watch` and the app call it
   on their timers. The last run is recorded where `memory status` already
   reads the last backup. Only one process backs up at a time: take the
   memory store's write lock, and skip on `conflict`.
3. **Retention:** after each snapshot, keep the newest `keep_snapshots`
   and move older ones to the system trash, or delete them. They are
   Monk's own files, not vault notes, so `remove_file` is allowed; say so
   in a comment.
4. **`monk memory restore --from-snapshot FILE [--apply]`:**
   - Same flow as `--from-neo4j`: a new store beside the current one,
     checked by the constraints, swapped in on `--apply`, the old one kept.
   - `--from-neo4j` and `--from-snapshot` are a required group.
5. **App:** the Memory page (phase 2) shows the schedule and the next run.
6. **Docs:** `memory.md`, `cli.md`, `commands.md`, `storage-tiers.md` (the
   risk row about a lost store).

## Tests

- `due` table tests.
- Retention keeps N, newest first.
- A restore from a snapshot round-trips the two-vault fixture
  (`crates/monk-memory/tests/memory.rs`).

## Success criteria

- [ ] PLAN.md "Scheduled backups… and snapshot retention" ticked
- [ ] PLAN.md's risk table says scheduled backups exist
