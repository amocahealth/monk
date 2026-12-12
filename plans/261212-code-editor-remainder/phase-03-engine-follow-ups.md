---
phase: 3
title: "Editor engine follow-ups"
status: pending
priority: P3
effort: "3d"
dependencies: [2]
---

# Phase 3: Editor engine follow-ups

## Goal

Finish ADR 0023's follow-up list and colour code blocks in notes with the
same grammars as code files.

## Current state (audit 2026-12-12)

- **Done:** find and replace (`monk-editor/src/find.rs`), auto-pairs
  (`engine/coding.rs`), and incremental parsing for code files
  (`engine/code.rs:113`, `Tree::edit`).
- **Open:**
  - Incremental parsing inside Markdown regions (`engine/syntax.rs`
    reparses a region whole).
  - Vim on the rope. Phase 2 does this; this phase only checks it.
  - Display-width columns for CJK.
  - Formatting toggles (bold, italic, code, link).
- **Code blocks in notes:** live preview colours them with syntect
  (`monk-editor/src/highlight.rs`), which lacks grammars the code view has
  (TypeScript, TOML, among others) and colours differently.

## Steps

1. **Incremental Markdown regions:** `Tree::edit` per region, with the same
   property test as for code (an edited tree equals a fresh parse).
2. **CJK widths:** columns by `unicode-width` for caret placement, vertical
   moves and the gutter. Add tests with mixed CJK and Latin lines.
3. **Formatting toggles:** Ctrl/Cmd+B, I, E and K in source mode and live
   preview. Toggle on every cursor, as one undo step.
4. **Code blocks by tree-sitter:** `highlight.rs` uses `monk_editor::lang`
   when the fence's language is known, and keeps syntect as the fallback
   for the rest. Published pages use the same function.

## Tests

- Property tests for 1. Unit tests for 2 and 3.
- Snapshot of a TypeScript block's HTML in live preview.

## Success criteria

- [ ] PLAN.md 4.5 "Editor engine follow-ups" ticked
