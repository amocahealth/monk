---
title: "Complete the Monk roadmap (PLAN.md phases 1–6)"
description: "Build every unchecked PLAN.md item in phase order, ADR-first where a decision is open, each work package verified with fmt, clippy, tests and an end-to-end run."
status: in-progress
priority: P1
effort: "104d"
branch: phase-5-sync-publish
tags: [feature, roadmap, rust]
blockedBy: []
blocks: []
created: 2026-12-08
---

# Complete the Monk roadmap

## Overview

Build every unchecked PLAN.md item in phase order, ADR-first where a decision
is open, each work package verified with fmt, clippy, tests and an end-to-end
run.

[PLAN.md](../../PLAN.md) stays the product roadmap. This plan is the execution
order. Contract: [brainstorm report](../reports/brainstorm-2026-12-08-complete-roadmap.md).
The audit of every item against the code (2026-12-08) is summarized in each
phase's "Current state" section; phases 16–19 were audited again on
2026-12-09.

Deep mode: phases 1–8 are detailed. Phases 9–19 are scoped with files and
steps, and each starts with a scout pass before code.

## Phases

| # | Phase | PLAN.md | Status |
|---|-------|---------|--------|
| 1 | [Foundation completion](./phase-01-foundation-completion.md) | 1 | Completed |
| 2 | [Vault writing](./phase-02-vault-writing.md) | 1.5 (+5 diff) | Completed |
| 3 | [Properties and types](./phase-03-properties-and-types.md) | 1.5 | Completed |
| 4 | [Databases](./phase-04-databases.md) | 1.5 | Completed |
| 5 | [Capture and periodic notes](./phase-05-capture-and-periodic-notes.md) | 1.5 | Completed |
| 6 | [Links and content](./phase-06-links-and-content.md) | 1.5 | Completed |
| 7 | [Search operators](./phase-07-search-operators.md) | 1.5 | Completed |
| 8 | [Canvas, import, export](./phase-08-canvas-import-export.md) | 1.5 exit | Completed |
| 9 | [Neo4j long-term memory](./phase-09-neo4j-long-term-memory.md) | 2 | Completed |
| 10 | [Agent core](./phase-10-agent-core.md) | 3 | Completed |
| 11 | [Semantic search, MCP, evals](./phase-11-agent-search-and-mcp.md) | 3 | Completed |
| 12 | [App shell and transport](./phase-12-app-shell-and-transport.md) | 4 | Completed |
| 13 | [App editor](./phase-13-app-editor.md) | 4 | Completed |
| 14 | [App navigation and views](./phase-14-app-navigation-and-views.md) | 4 | Completed |
| 15 | [Tray, agent panel, snippets](./phase-15-app-capture-agent-theming.md) | 4 exit | In progress (built; exit check needs a person) |
| 16 | [Git in app, publish, large files](./phase-16-sync-publish-remainder.md) | 5 | Pending |
| 17 | [P2P sync and shared vaults](./phase-17-p2p-sync-and-shared-vaults.md) | 5 | Pending |
| 18 | [Plugins, local API, clipper](./phase-18-plugins-api-clipper.md) | 6 | Pending |
| 19 | [Mobile and long tail](./phase-19-platforms-and-long-tail.md) | 6 exit | Pending |

## Follow-on plans (2026-12-09)

Work this plan does not cover, found in PLAN.md's open items and ideas,
docs/app.md's "Not there yet" list and docs/parity.md:

| Plan | Covers | ADRs |
|---|---|---|
| [Close the open roadmap items](../261209-0653-close-open-roadmap-items/plan.md) | Phase 1 tie-break, the promotion-default question, exit evidence for phases 3 and 4, stale parity rows | none |
| [Packaging and releases](../261209-0653-packaging-and-releases/plan.md) | App bundles, `monk://` on macOS and Windows, a release workflow | 0017 |
| [Desktop app gaps](../261209-0653-desktop-app-gaps/plan.md) | Capture key on Wayland, source-mode colours, several vaults in one window | 0020 |
| [Review and digests](../261209-0653-review-and-digests/plan.md) | Spaced repetition, weekly digests, chat in shared vaults (after phase 17) | 0018, 0019 |

## Follow-on plans (2026-12-12)

PLAN.md gained phases this plan predates: 2.5 (Relate-first memory, ADR
0029), 4.6 (the code editor, ADRs 0026 and 0027) and 7 (research, ADR
0030). Their first slices landed outside this plan; the rest, and the app
gaps a docs-against-code audit found, are here:

| Plan | Covers | ADRs |
|---|---|---|
| [Research remainder](../261212-research-remainder/plan.md) | Phase 7: loose ends, lab data, agent research tools, PDF highlights and bibliographies, Zotero | written when a heavy dependency is chosen |
| [Memory in the app](../261212-memory-in-the-app/plan.md) | Phase 2.5: keychain, Memory page, scheduled backups, restore from a snapshot, a real Neo4j check | none |
| [Code editor remainder](../261212-code-editor-remainder/plan.md) | Phases 4.5 and 4.6: more language-server features, source mode on the code view, engine follow-ups, Open VSX | TextMate engine, if built |
| [App wiring and fixes](../261212-app-wiring-and-fixes/plan.md) | Files opened directly, git in the app (with phase 16 here), ` ```query ` blocks, small fixes | none |

## ADRs written before their code

| ADR | Decision | Phase | Status (2026-12-12) |
|---|---|---|---|
| 0011 | Plugin runtime (WASM components on wasmtime) | 18 | Not written |
| 0012 | Embedding provider | 11 | Accepted |
| 0013 | Working-memory storage | 10 | Accepted |
| 0014 | Relate transport (+ bundled renderers) | 12 | Accepted |
| 0015 | Peer-to-peer sync (Loro/Automerge over iroh) | 17 | Not written |
| 0016 | Encryption at rest | 19 | Not written |
| 0017–0020 | Reserved by the follow-on plans above | — | 0017 accepted; 0018–0020 not written |

## Done means, per phase

- `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings` and `cargo test` are green, with graph tests not skipped.
- An end-to-end run on a copy of `examples/vault` has been read.
- `docs/`, the command table in `docs/commands.md` and the PLAN.md ticks change in the same commit.
- One conventional commit per work package on the working branch. Never merged to main.

## External prerequisites (recorded, not faked)

| Need | Blocks | Unblock |
|---|---|---|
| `ANTHROPIC_API_KEY` | Live agent smoke test, eval scores, the phase 3 "answers with citations" exit | `export ANTHROPIC_API_KEY=…` |
| A real 1k+ Obsidian vault path | Phase 1 exit (falls back to a public sample vault) | User gives a path |
| Android SDK / Xcode | Mobile device run (phase 19) | Install a toolchain |
| Chromium | `monk export --pdf` end-to-end check | Install chromium |
| Human daily use | The phase 4 "week of daily use" exit | Manual |

## Success criteria

- [ ] Every PLAN.md item is ticked, or marked blocked with its unblock command
- [ ] The exit criteria of phases 1, 1.5, 2 and 5 are shown. The criteria for phases 3, 4 and 6 are shown, or their external prerequisite is recorded
- [ ] ADRs 0011–0016 accepted and indexed
