---
title: "Long-term memory in the app (PLAN.md phase 2.5)"
description: "Finish Relate-first memory: the backup password in the keychain, a Memory page and Promote in the app, scheduled backups, restore from a snapshot, and a check against a real Neo4j."
status: in-progress
priority: P1
effort: "6d"
branch: feat/memory-in-the-app
tags: [feature, memory, app, rust]
blockedBy: []
blocks: []
created: 2026-12-12
---

# Long-term memory in the app

## Overview

Phase 2.5's core landed on 2026-12-12 (commit b98a81c, ADR 0029):

- the memory store in the user's data folder;
- `monk promote` in one transaction;
- read-only recall;
- `monk memory backup`/`restore`/`snapshot`/`status`;
- `monk doctor`.

Everything is in the CLI. The app has no Memory page, backups run only by
hand, and the Neo4j password sits in an env file.

`monk promote --suggest` is planned in
[close the open roadmap items](../261209-0653-close-open-roadmap-items/phase-02-promotion-candidates.md)
(phase 2), updated for the memory store. It is not repeated here.

## Phases

| # | Phase | Effort | Status |
|---|-------|--------|--------|
| 1 | [Backup password in the keychain](./phase-01-keychain.md) | 1d | Done (2026-12-12) |
| 2 | [Memory page and Promote in the app](./phase-02-memory-page.md) | 2d | Done (2026-12-12) |
| 3 | [Scheduled backups, retention, restore from a snapshot](./phase-03-scheduled-backups.md) | 2d | Done (2026-12-12) |
| 4 | [Check against a real Neo4j](./phase-04-real-neo4j.md) | 1d | Done locally (2026-12-13); TLS half not run |

## Sources

| Open item | Where it is recorded |
|---|---|
| The backup password in the OS keychain | PLAN.md phase 2.5 |
| Long-term memory in the app | PLAN.md phase 2.5 |
| Scheduled backups and snapshot retention | PLAN.md phase 2.5 |
| Restore only from Neo4j (`--from-neo4j`, "the only source for now") | `monk-cli/src/cli.rs:624` |
| Backup and restore against a real Neo4j 2026.x | PLAN.md phase 2.5; the test exists, gated on `MONK_TEST_NEO4J_ENV` |

## Rules this plan keeps (CLAUDE.md)

- Every feature works with no Neo4j.
- Memory store writes are one transaction each, retried on `conflict`.
- Long-term memory never deletes a note.
- A remote Neo4j needs TLS; credentials never go in `config.toml`.
- App logic lives in `monk-app`, unit-tested; the desktop crate only draws.

## Done means

- fmt, clippy (no warnings) and test green. Memory tests not skipped; the
  Neo4j test is reported as run or skipped.
- `docs/memory.md`, `docs/app.md`, `docs/configuration.md`, `docs/cli.md`
  and PLAN.md change with the code.

## Success criteria

- [ ] Every phase 2.5 item ticked
- [ ] Phase 2.5's exit criteria shown, including the remote half against a real Neo4j over TLS
