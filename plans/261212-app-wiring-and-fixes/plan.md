---
title: "App wiring and small fixes"
description: "Close the gaps a docs-against-code audit found outside the big phases: files the app cannot open, ```query blocks that parity promised, and a handful of small CLI, git and Windows fixes."
status: pending
priority: P2
effort: "4d"
branch: feat/app-wiring-and-fixes
tags: [feature, fix, app, rust]
blockedBy: []
blocks: []
created: 2026-12-12
---

# App wiring and small fixes

## Overview

On 2026-12-12 the docs were checked against the code (see the
[journal](../journals/2026-12-12-docs-sync-and-next-plans.md)). Most of the
drift was in the docs and is fixed. This plan covers what was left in the
code: small gaps no phase owns.

Git in the app, also found by the audit, is already planned in detail in
[the roadmap plan's phase 16](../261208-0336-complete-roadmap/phase-16-sync-publish-remainder.md);
do it from there.

## Phases

| # | Phase | Effort | Status |
|---|-------|--------|--------|
| 1 | [Files opened from the file list](./phase-01-open-any-file.md) | 1d | Pending |
| 2 | [```query blocks in notes](./phase-02-query-blocks.md) | 1.5d | Pending |
| 3 | [Small fixes](./phase-03-small-fixes.md) | 1.5d | Pending |

## Sources

| Gap | Where it was found |
|---|---|
| Audio, video, `.ipynb` and data files show "can't be shown here yet" | `monk-desktop/src/ui/panels.rs:451`, `actions/mod.rs:215` |
| ` ```query ` blocks are named in docs/parity.md but not built | `docs/parity.md` (search table), no handler in `monk-vault` or `ui/markdown.rs` |
| `monk-git`'s exclude list lacks `.monk/cache/` and `.monk/sync.lock` | `monk-git/src/lib.rs:23-38` vs `monk-app/src/lib.rs:187` |
| `bridges --apply` without `--link` does nothing silently | `monk-cli/src/research.rs:304-308` |
| `export --bundle/--json` ignores `--open` | `monk-cli/src/main.rs:417-423` |
| Windows: a case-only rename is refused; any file passes `is_program` | `monk-vault/src/edit.rs:693`, `monk-lsp/src/servers.rs:190` |
| `chrono` is unmaintained (RUSTSEC-2026-0543) | PLAN.md phase 4.5; `deny.toml` ignores it |

## Done means

- fmt, clippy and test green (graph tests not skipped).
- The docs that describe each gap change with its fix. In particular,
  `docs/app.md`'s "Not there yet" and `docs/parity.md`'s query row.

## Success criteria

- [ ] Every row above is fixed, or recorded in PLAN.md with why not
