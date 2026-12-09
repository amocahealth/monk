---
title: "Review and digests"
description: "Build PLAN.md's later ideas: spaced repetition from flashcard blocks, a weekly digest of what changed, and chat inside shared vaults once those exist."
status: pending
priority: P3
effort: "9d"
branch: phase-5-sync-publish
tags: [feature, rust, agent]
blockedBy: []
blocks: []
created: 2026-12-09
---

# Review and digests

## Overview

Build PLAN.md's later ideas: spaced repetition from flashcard blocks, a
weekly digest of what changed, and chat inside shared vaults once those
exist.

Source: PLAN.md "Later / ideas"; docs/parity.md "Chat in a space" (`later`).

## Phases

| # | Phase | Status |
|---|-------|--------|
| 1 | [Spaced repetition](./phase-01-spaced-repetition.md) | Pending |
| 2 | [Weekly digests](./phase-02-weekly-digests.md) | Pending |
| 3 | [Chat in shared vaults](./phase-03-chat-in-shared-vaults.md) | Pending (blocked) |

## Cross-plan dependencies

| Relationship | Plan | Status |
|---|---|---|
| Phase 3 blocked by | [Complete the roadmap, phase 17 (P2P sync and shared vaults)](../261208-0336-complete-roadmap/phase-17-p2p-sync-and-shared-vaults.md) | pending |

## Decisions first

- **ADR 0018, where review state lives** (phase 1).
- **ADR 0019, digests and where they run** (phase 2): local only, or also a
  scheduled cloud agent, which would send note text off the machine.

## Done means

- fmt, clippy `-D warnings`, `cargo test` green; graph tests not skipped.
- Every write to a note goes through `monk_vault::edit` (a reviewed patch or
  a create-if-absent `FileOp`).
- Schema changes in both `monk-graph/src/schema.rs` and `docs/data-model.md`.
- Docs, README command table and PLAN.md ticks in the same commit; the
  ideas move from "Later" into a phase in PLAN.md when work starts.

## Success criteria

- [ ] ADRs 0018 and 0019 accepted
- [ ] `monk review` runs a session over due cards and saves the schedule
- [ ] `monk digest` writes a week's digest note
- [ ] Phase 3 started only after shared vaults land
