---
phase: 1
title: "Tie-break for notes that share a name"
status: pending
priority: P1
effort: "1.5d"
dependencies: []
---

# Phase 1: Tie-break for notes that share a name

## Goal

When two notes share a file name, `[[Name]]` resolves to the same note in
Monk as in Obsidian.

## Current state (audit 2026-12-09)

- `Resolver` (`crates/monk-vault/src/resolve.rs`) sorts candidates by path
  length, then alphabetically (`resolve.rs:90`). `resolve(target)` (line 95)
  takes no source note, so it cannot prefer the linking note's folder.
- Attachments already resolve relative to the linking note:
  `resolve_from(target, from)` (`resolve.rs:185`), which joins the target to
  the note's folder first. Note resolution can follow the same shape.
- Callers of `Resolver::resolve`: `fix.rs:48-62`, `monk-agent/src/tools.rs:191`,
  `monk-agent/src/eval.rs:64`, `monk-cli/src/semantic.rs:292-405`;
  `resolve_all` is used by `files.rs:581,671` and `monk-publish/src/lib.rs:143`.
- The incremental edge rebuild (PLAN.md phase 1) re-resolves only notes whose
  resolution can change. If resolution starts depending on the linking note's
  folder, that set changes too.

## Steps

1. **Find Obsidian's rule by test, not memory.** Build a small vault with
   `A/Topic.md`, `B/Topic.md`, `Topic.md`, and linking notes in the root,
   `A/` and `B/C/`. Open it in Obsidian (with "Shortest path when possible"
   and with "Relative path" link formats) and record where each `[[Topic]]`
   goes. Save the vault under `crates/monk-vault/tests/fixtures/tie-break/`
   with the observed answers as the expected results.
2. If the source folder matters, add `Resolver::resolve_from(target, from)`
   for notes, with `resolve` kept for callers that have no source (the agent's
   bare lookups). Make `resolve_all` pass each note's own id.
3. Update the incremental rebuild so a note added or removed in a folder also
   re-resolves links from notes in that folder that use the shared name.
4. If Obsidian's rule matches today's (shortest path, then alphabetical),
   keep the code and add the fixture as a regression test only.
5. Docs: `docs/vault-format.md` (link resolution), the doc comment at
   `resolve.rs:31`.

## Tests

- The fixture vault's expected answers, through `resolve_all`.
- `monk index` on a copy of the fixture: `LINKS_TO` edges match the answers.
- Incremental: add `A/Topic.md` after indexing; a link from `A/` moves to it
  and no other link changes.

## Success criteria

- PLAN.md phase 1's last item is ticked, and its exit note no longer lists
  the tie-break as "the one known difference".

## Risks

- Obsidian's answer may depend on its "new link format" setting. Record the
  behaviour for the default setting and say which one Monk follows.

## Todo

- [ ] Fixture vault checked in Obsidian
- [ ] Resolver change (or regression test only)
- [ ] Incremental rebuild covers folder-relative resolution
- [ ] Docs + PLAN.md tick
