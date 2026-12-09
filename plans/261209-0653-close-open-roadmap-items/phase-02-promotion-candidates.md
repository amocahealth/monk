---
phase: 2
title: "Promotion candidates"
status: pending
priority: P2
effort: "2d"
dependencies: []
---

# Phase 2: Promotion candidates

## Goal

Close PLAN.md's open question "what gets promoted by default". Nothing is
still promoted on its own, but Monk can suggest notes that look ready for
long-term memory, and the user promotes the ones they pick.

## Current state (audit 2026-12-09)

- `monk promote` takes a scope: tags, folders, ids, saved queries
  (`ScopeConfig`, `monk-core/src/config.rs:188-199`); `monk_memory::promote::select`
  (`promote.rs:46`) picks the notes, `stage`/`push` send them through
  `relate push` (dry run first, `--apply` to push).
- Nothing suggests candidates. The agent's `remember` tool records working
  memory, not promotion.
- Link suggestions already show the review pattern to copy: `monk suggest-links`
  with `--pick`, `--apply`, `--dismiss`.

## Decision

Record in PLAN.md's open-questions table: **default stays "nothing"**;
candidates are suggestions only. This is additive and reversible, so it needs
no ADR. If the user wants promotion to happen without review, that would
need an ADR.

## Steps

1. Deterministic first: score each note that is not yet promoted from signals
   the graph already has: backlink count, days since last edit (stable notes),
   length, being linked from more than one folder, `type:` set. Write the
   weights in `[memory.suggest]` with defaults.
2. `monk promote --suggest [-n 20]`: a ranked list with the reasons
   ("12 backlinks, unchanged for 90 days"). `--pick 1,3` runs the normal
   promote dry run on those ids; `--apply` pushes. `--dismiss 2` keeps a note
   off later lists (`.monk/memory/dismissed.json`).
3. Agent rationale (optional, after the baseline): `monk promote --suggest
   --explain` asks the agent for a one-line reason per candidate. It sends
   only titles and excerpts, as the agent does already.
4. Docs: `docs/memory.md` ("Suggestions"), `docs/cli.md`, `docs/configuration.md`,
   README command table.

## Tests

- Scoring is deterministic on `examples/vault` (a snapshot of the ranked ids).
- Promoted and dismissed notes never appear.
- `--pick` without `--apply` changes nothing in Neo4j (the existing
  promotion test harness).

## Success criteria

- The open question is closed in PLAN.md with the decision.
- A suggestion can be promoted in two commands, and nothing is promoted
  without `--apply`.

## Todo

- [ ] Decision recorded in PLAN.md
- [ ] Scoring + `--suggest` / `--pick` / `--dismiss`
- [ ] Optional `--explain`
- [ ] Docs + README table
