---
phase: 2
title: "Weekly digests"
status: pending
priority: P3
effort: "2d"
dependencies: []
---

# Phase 2: Weekly digests

## Goal

`monk digest` writes a note of what changed in the vault over a period
(notes created, edited, moved and trashed; tasks done; new links), and can
run on a schedule.

## Current state (audit 2026-12-09)

- The facts exist: `Note.mtime` (`monk-core/src/note.rs:125`), history
  snapshots in `.monk/history/`, the trash log `.monk/trash.jsonl`, rename
  records (`former_ids`), `Task` nodes with status, and `monk git log` when
  git is on.
- Periodic notes and templates exist (`monk week`, `Weekly.md`), so a digest
  can follow the same template machinery.
- PLAN.md's idea names Managed Agents for scheduling, with "needs its own ADR".

## Decision first

**ADR 0019, digests and where they run.** Local first: `monk watch` (or the
OS scheduler) runs `monk digest` on a schedule, and an optional summary
paragraph comes from the agent with the excerpts it reads, as `monk ask`
does. A cloud schedule (Managed Agents) would send note text off the
machine; it should be opt-in per vault, if it is allowed at all.

## Steps

1. ADR 0019.
2. Collect the period's changes (pure, in `monk-vault`/`monk-graph`), from
   the sources above. Deterministic; no agent needed.
3. `monk digest [--since 7d | --week 2026-W50] [--apply]`: preview the note,
   write it with `--apply` as a create-if-absent `FileOp` in
   `[digest] folder` (default `Digests/`), from `Templates/Digest.md` if
   present.
4. `--summary`: an agent-written paragraph added at the top, proposed for
   approval like any agent write.
5. `[digest] every = "weekly"` makes `monk watch` (and the app while open)
   write the digest once per period; a second run in the same period does
   nothing.
6. Docs: `docs/cli.md`, `docs/configuration.md`, README table.

## Tests

- A scripted week on a copy of `examples/vault` (create, edit, move, trash,
  tick a task) gives the expected digest sections.
- Running twice in one period writes one note.
- Without `--summary`, nothing calls the API.

## Todo

- [ ] ADR 0019
- [ ] Change collection
- [ ] `monk digest`
- [ ] Optional agent summary
- [ ] Scheduled runs
- [ ] Docs
