---
title: "Phase 5: Templates, periodic notes, dates, tasks, zettel (PLAN.md phase 1.5)"
status: completed
priority: P1
effort: "4d"
dependencies: [3]
---

# Phase 5: Templates, periodic notes, dates, tasks, zettel (PLAN.md phase 1.5)

## Goal

The Obsidian Templates, Daily/Periodic Notes and Tasks workflows run
headless:
- full template variables and prompts
- daily, weekly and monthly notes honouring Obsidian settings
- `Date` nodes
- `Task` nodes with due dates and toggling by patch
- zettel notes

## PLAN.md items covered

- Templates folder and variables (`{{type}}`, prompts)
- Daily notes (`monk today`, `monk daily`, `.obsidian/daily-notes.json`), weekly and monthly notes
- `Date` nodes + `monk day`
- Tasks + `monk tasks` + `monk done`
- `monk new --zettel`

## Current state (audit 2026-12-08)

| Item | State | Evidence |
|---|---|---|
| Template vars | Partial | `monk-app/src/template.rs` has title, date, time and formats. `{{type}}` and prompts missing |
| Daily | Partial | `monk daily` (`main.rs:135`), `App::daily` (`lib.rs:449-485`). `daily-notes.json` not read; no `today`, `week` or `month` |
| Date nodes | Not started | no label |
| Tasks | Partial (editor only) | `monk-editor/src/render.rs:47-54`, `blocks.rs` `toggle_task`. No `Task` nodes or CLI |
| Zettel | Not started | |

## Files

- Move: template rendering from `monk-app/src/template.rs` to `crates/monk-vault/src/template.rs` (the CLI and app share it; `monk-app` re-exports it). Logic belongs in a library, and `monk-cli` must not depend on app internals for this.
- Create: `crates/monk-vault/src/periodic.rs` (settings: `.obsidian/daily-notes.json`, periodic-notes plugin settings if present, else `[periodic]` in config), `crates/monk-vault/src/tasks.rs`
- Modify:
  - `parse.rs` (tasks with status chars, `📅 YYYY-MM-DD`, `due:: YYYY-MM-DD`, `⏳`/`🛫`/`✅` dates, block `^id` if present)
  - `schema.rs` + `docs/data-model.md` (`Date {day}` constraint, `ON_DAY`/`DUE_ON` edges, `Task {note_id, line, text, status, due}` keyed by note + ordinal)
  - CLI: `today`, `daily`, `week`, `month`, `day`, `tasks`, `done`, `new --zettel`
- Docs: `docs/cli.md`, `docs/vault-format.md`, `docs/configuration.md`, README

## Steps

1. Move the template module; add `{{type}}` and prompts (`{{prompt:Question}}`; asked on a TTY, or `--var key=value`; the app passes values).
2. Periodic notes: read `daily-notes.json` (`folder`, `format`, `template`), with fallback to `[app] daily_folder`. Weekly and monthly use the same structure. `monk today` = `monk daily` with no date. Creation goes through `FileOp` create-if-absent.
3. `Date` nodes: a daily note's day, every date-typed property value (phase 3), and links to `[[YYYY-MM-DD]]` all meet on `(:Date {day})`. `monk day <date>` lists everything on that day.
4. Tasks:
   - Parsed into `Task` nodes (ignoring code blocks), with `DUE_ON` → `Date`.
   - `monk tasks [query]` takes `status:`, `due:<date|before:|after:>` and text filters.
   - `monk done <task>` builds a patch that flips `[ ]`→`[x]` and appends `✅ date` (Tasks-plugin style, behind `[tasks] done_date = true`), hash-checked.
5. `monk new --zettel ["title"]`: a `YYYYMMDDHHmm` file name (Obsidian's unique-note format, configurable).

## Tests

- `daily-notes.json` honoured (folder, moment format).
- A week-number note name.
- A daily note, a date property and a date link meet on one `Date` node.
- Task parse table (status chars, emoji dates, `due::`, inside code → ignored).
- `monk done` patch preview, then apply (snapshot taken).

## Todo

- [x] Move template.rs to monk-vault; {{type}}; prompts
- [x] Periodic settings + today/daily/week/month
- [x] Date nodes + monk day
- [x] Task nodes + monk tasks + monk done
- [x] monk new --zettel
- [x] Example vault daily + tasks; docs; ticks
