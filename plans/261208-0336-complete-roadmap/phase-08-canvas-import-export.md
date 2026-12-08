---
title: "Phase 8: Canvas, import, export; phase 1.5 exit (PLAN.md phase 1.5)"
status: todo
priority: P1
effort: "5d"
dependencies: [3, 4, 5, 6, 7]
---

# Phase 8: Canvas, import, export; phase 1.5 exit (PLAN.md phase 1.5)

## Goal

- JSON Canvas files enter the graph and render offline.
- Imports cover AnyType, Notion and Logseq exports.
- Exports produce a Markdown bundle and JSON.
- The phase 1.5 exit criteria are checked.

## PLAN.md items covered

- JSON Canvas (`.canvas`) into the graph + offline HTML render
- Import: AnyType Markdown export, Notion export, Logseq
- Export: Markdown bundle with attachments, JSON
- Phase 1.5 exit criteria

## Current state (audit 2026-12-08)

- Canvas is partial: `FileKind::Canvas` exists and is watched and editable,
  but it is not parsed or rendered.
- Import is not started.
- `monk export` is single-note HTML/PDF only (`main.rs:195-210`).

## Files

- Create:
  - `crates/monk-vault/src/canvas.rs` (JSON Canvas 1.0: text/file/link/group nodes, edges; unknown keys preserved)
  - `crates/monk-vault/src/import/{mod.rs,anytype.rs,notion.rs,logseq.rs}`
  - `crates/monk-view` canvas renderer (offline HTML, CSP-locked, `textContent` only)
- Modify:
  - `schema.rs` + `docs/data-model.md` (`Canvas` as a `File` or a note-like node; `CONTAINS` to the notes and files on it; edges as `CANVAS_EDGE {label}`)
  - CLI: `canvas <file> [--html]`, `import anytype|notion|logseq <path> [--apply]`, `export --bundle <dir> | --json`
- Docs: `docs/vault-format.md`, `docs/cli.md`, README, parity statuses

## Steps

1. Canvas: parse, index, render. Scout the jsoncanvas.org spec.
2. Imports: each importer produces a list of `FileOp::Put` plus a report (dry run by default, `--apply` writes). AnyType types and relations → `.monk/types/*.toml` + typed properties (phase 3). Notion strips the UUID suffixes and rewrites links; CSV databases → notes + a `.base`. Logseq properties `key:: value` → frontmatter; block refs → `^id` (phase 6); journals → daily notes (phase 5).
3. Export: `--bundle <dir>` copies the notes plus the attachments they reference (with a resolved-link check). `--json` writes notes, properties, links and tasks as one JSON file (schema documented).
4. Phase 1.5 exit: the example vault has typed Book/Person/Task notes, the reading-list base (phase 4), daily notes and tasks. Every write command shows its patch first (grep CLI handlers: each write path goes through a preview). Record the check.

## Tests

- Canvas round trip preserves unknown keys. The rendered HTML has no `https://`.
- One small fixture export per importer → expected files.
- Bundle: every link inside it resolves.

## Todo

- [ ] Canvas parse + graph + HTML render
- [ ] Import AnyType / Notion / Logseq
- [ ] Export bundle + JSON
- [ ] Phase 1.5 exit-criteria check
- [ ] Docs + ticks
