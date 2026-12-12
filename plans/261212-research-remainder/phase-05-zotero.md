---
phase: 5
title: "Zotero beyond an import"
status: pending
priority: P3
effort: "2d"
dependencies: [1]
---

# Phase 5: Zotero beyond an import

## Goal

Zotero annotations reach the source's note. A library can stay in step
with Zotero without importing it again by hand.

## Current state (audit 2026-12-12)

- `monk_research::zotero` reads a library or collection through Better
  BibTeX's JSON-RPC on loopback (`zotero::DEFAULT_URL`,
  `monk-research/src/zotero.rs:14`).
- It has been tested only against a fake endpoint, never a real Zotero.
- It imports metadata only. There is no annotation import and no sync. A
  re-import fills empty fields by citekey or identifier.

## Steps

1. **Run against a real Zotero 7 with Better BibTeX.** Record what works.
2. **Annotations:**
   - Better BibTeX exposes item attachments and annotations (check its
     current JSON-RPC methods first).
   - Write them under a `## Annotations` heading in the source's note, each
     with its page and colour.
   - A re-import replaces only that section. A reviewed patch.
3. **Sync on request:** `monk import zotero --sync` and **Sync with Zotero**
   in the Library.
   - Remember the last sync time per collection in
     `.monk/research/zotero.toml`.
   - Ask only for items changed since then.
   - Show the plan, write with `--apply`.
   - It never runs in the background.
4. **Docs:** `research.md` (Zotero), `cli.md`.

## Tests

- Fake endpoint: annotations land under the heading, and a second sync with
  no changes plans nothing.

## Success criteria

- [ ] PLAN.md "Zotero annotations… and a live sync" ticked, with the Zotero version it ran against
