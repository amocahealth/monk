---
title: "Close the open roadmap items"
description: "Finish the few PLAN.md items and exit checks that are still open after phases 1 to 4 landed: the shared-name tie-break, the promotion-default question, and the evidence for each exit."
status: pending
priority: P1
effort: "4.5d"
branch: phase-5-sync-publish
tags: [feature, docs, rust]
blockedBy: []
blocks: []
created: 2026-12-09
---

# Close the open roadmap items

## Overview

Finish the few PLAN.md items and exit checks that are still open after phases
1 to 4 landed: the shared-name tie-break, the promotion-default question, and
the evidence for each exit.

Phases 1–15 of [the roadmap plan](../261208-0336-complete-roadmap/plan.md)
are built. The open items below were left as follow-ups or open questions
and are in no phase file yet.

## Phases

| # | Phase | Status |
|---|-------|--------|
| 1 | [Tie-break for notes that share a name](./phase-01-shared-name-tie-break.md) | Pending |
| 2 | [Promotion candidates](./phase-02-promotion-candidates.md) | Pending |
| 3 | [Exit evidence and parity refresh](./phase-03-exit-evidence-and-parity.md) | Pending |

## Sources

| Open item | Where it is recorded |
|---|---|
| Ambiguous link names: match Obsidian's tie-break | PLAN.md phase 1 (the one unticked item) |
| What gets promoted by default | PLAN.md "Open questions" (decide by the end of phase 2) |
| Phase 3 exit: answers with citations, live eval scores | PLAN.md phase 3 status; needs `ANTHROPIC_API_KEY` |
| Phase 4 exit: a week of daily use | PLAN.md phase 4 status; needs a person |
| Stale rows in docs/parity.md | Rows still marked `3` or `4` for features that have landed |

## Done means

- `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
  green, graph tests not skipped (and once with `MONK_RELATE_SERVE=1` for
  `monk-graph`).
- Docs, PLAN.md ticks and the parity table change in the same commit.
- Each exit check is recorded either as met (with evidence) or as blocked
  with its unblock command. None is ticked without evidence.

## Success criteria

- [ ] PLAN.md phase 1 has no open item and its exit note mentions the tie-break
- [ ] The promotion-default question is closed in PLAN.md's table
- [ ] Phases 3 and 4 exits are met, or recorded as blocked with what unblocks them
- [ ] docs/parity.md has no row whose status is older than the code
