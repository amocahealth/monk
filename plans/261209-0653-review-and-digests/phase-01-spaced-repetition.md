---
phase: 1
title: "Spaced repetition"
status: pending
priority: P3
effort: "3d"
dependencies: []
---

# Phase 1: Spaced repetition

## Goal

Cards written in notes are scheduled for review; `monk review` and an app
pane show the due ones, and answers update their schedule.

## Current state (audit 2026-12-09)

- Nothing exists: no flashcard parsing, no `Card` label, no review command.
- Pieces to reuse: tags and blocks are parsed (`Block` nodes with `^id`
  anchors), tasks show the pattern for items inside notes (`Task` nodes,
  `monk done` as a patch), and app panes exist (`monk-app/src/panes.rs`).

## Decision first

**ADR 0018, where review state lives.** Options:
- In the note, as the Obsidian Spaced Repetition plugin does: an HTML
  comment after each card (`<!--SR:!2026-12-10,3,250-->`). The vault stays
  the source of truth and Obsidian users keep their schedules, but every
  review session changes notes (history snapshots, git commits).
- In `.monk/review/` (an append-only log). Notes stay untouched, but the
  schedule is not in the vault and is not rebuildable by `monk index`, so it
  needs backing up like the vault.
Recommendation to check: the plugin's in-note format, with one patch per
review session (not per card), so Monk and Obsidian read the same cards.

## Steps

1. ADR 0018.
2. Parse cards in notes tagged `#flashcard` (the plugin's default tag):
   `question::answer`, `question:::answer` (both ways), multi-line cards
   split by `?`, cloze `==text==`. Pure parser in `monk-vault`, with tests on
   the plugin's documented examples.
3. Graph: `(:Card {id, note, kind, due, interval, ease})-[:IN]->(:Note)`,
   rebuilt by `monk index` from the notes. Add the label to `schema.rs` and
   `docs/data-model.md` (not promoted to the memory store, so no uniqueness constraint
   unless that changes).
4. Scheduling: the plugin's SM-2 variant (ease starts at 250), so schedules
   match; isolate it behind one function for a later FSRS option.
5. `monk review [--deck TAG] [-n 20]`: a terminal session (show, reveal,
   hard / good / easy); at the end, one patch preview of the schedule
   changes, written with `--apply` or a confirm.
6. App: a "Review" pane with the same flow; logic in `monk-app`.
7. Docs: `docs/vault-format.md` (card syntax), `docs/cli.md`, `docs/app.md`,
   README table, a new parity row "Spaced repetition".

## Tests

- Parser fixtures, including cards inside code blocks (ignored) and
  `%%comments%%` (ignored).
- Scheduler: the plugin's published intervals for a fixed answer sequence.
- A review session on a copy of `examples/vault` writes one patch, hash-checked.

## Todo

- [ ] ADR 0018
- [ ] Card parser
- [ ] `Card` nodes + schema docs
- [ ] Scheduler
- [ ] `monk review`
- [ ] App review pane
- [ ] Docs + parity
