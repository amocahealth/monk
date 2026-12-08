---
title: "Phase 4: Databases (.base) completion (PLAN.md phase 1.5)"
status: completed
priority: P1
effort: "3d"
dependencies: [3]
---

# Phase 4: Databases (.base) completion (PLAN.md phase 1.5)

## Goal

`.base` evaluation is complete:
- summaries
- ` ```base ` blocks inside notes indexed as embedded views
- view kinds `kanban` and `calendar` modelled headless (grouped and dated rows), so phase 14 only draws them

The phase 1.5 exit check: a reading-list `.base` gives the same rows in Monk
and in Obsidian.

## PLAN.md items covered

- `.base` parsed and evaluated: add `summaries`
- `monk base` (built already; tick it)
- ` ```base ` blocks
- View kinds `board` (named `kanban`, per ADR 0007) and `calendar`

## Current state (audit 2026-12-08)

| Item | State | Evidence |
|---|---|---|
| Parser + evaluator | Partial | `crates/monk-vault/src/base.rs` (616 lines), `expr.rs` (874). `base.rs:7`: summaries not computed |
| `monk base` | Done, unticked | `main.rs:140-149` |
| ` ```base ` blocks | Not started | `parse.rs:120-143` strips code blocks with no base handling |
| kanban/calendar | Partial | `base.rs:47-64` parses `kanban`, `calendar`, `image`, `date`. The desktop draws a table for every kind |

The plan said `board`. ADR 0007 and the code say `kanban`. Fix PLAN.md and `docs/parity.md` wording to `kanban`; the code does not change.

## Files

- Modify:
  - `crates/monk-vault/src/base.rs` (summaries: Obsidian's built-ins such as Average, Min, Max, Sum, Range, Median, Stddev, Earliest, Latest, Checked, Unchecked, Empty, Filled, Unique, plus formula summaries; scout the current Obsidian Bases docs for the exact names)
  - `crates/monk-vault/src/parse.rs` (record ` ```base ` blocks: note id, index, raw YAML)
  - `crates/monk-graph/src/schema.rs` + `docs/data-model.md` (`(:Note)-[:EMBEDS_VIEW]->(:View {note_id, index})` or a property list; choose the smallest shape)
  - `crates/monk-app/src/lib.rs` (`BaseResult` gains `groups` for kanban and `by_day` for calendar)
  - CLI `monk base` (`--format json` includes summaries and groups; a summaries row in the table)
  - `examples/vault/Reading list.base` + a note with a ` ```base ` block
- Docs: `docs/vault-format.md`, `docs/cli.md`

## Steps

1. Scout the current Obsidian Bases summaries spec (`ak-docs-seeker` or web). Record the source URL in `docs/vault-format.md`.
2. Implement summaries per column and view (in `views[].summaries`) over the filtered rows.
3. ` ```base ` blocks: parse, index, and evaluate with `this` = the containing note (Obsidian semantics). `monk base <note.md> --block N`.
4. kanban: rows grouped by `groupBy` in `groupOrder`. calendar: rows bucketed by the `date` property per day (needs phase 3 typed dates).
5. Exit check: build a reading-list base over typed Book notes (phase 3). Write down the expected rows from Obsidian's documented semantics, and assert `monk base -f json` equals them. Note in the report that a manual Obsidian side-by-side is still advised.

## Tests

- A summary unit test per built-in.
- A ` ```base ` block with `this.file.name` filters.
- kanban and calendar grouping tests.
- The CSV/JSON output includes summaries.

## Todo

- [x] Scout Obsidian summaries spec
- [x] Summaries
- [x] ```base blocks indexed + monk base --block
- [x] kanban groups + calendar buckets (headless)
- [x] Reading-list exit check
- [x] Rename board→kanban in PLAN.md/parity; docs; ticks
