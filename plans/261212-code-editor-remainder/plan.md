---
title: "Code editor remainder (PLAN.md phases 4.5 and 4.6)"
description: "Use the language-server features the client already announces, move whole-note source mode onto the code view, finish the editor engine's follow-ups, then extensions from Open VSX."
status: pending
priority: P2
effort: "14d"
branch: feat/code-editor-remainder
tags: [feature, editor, lsp, rust]
blockedBy: []
blocks: []
created: 2026-12-12
---

# Code editor remainder

## Overview

Phase 4.6 already has:

- 13 tree-sitter languages;
- the engine-drawn code view;
- projects and workspace trust;
- language servers: diagnostics, completion, hover, definition, references,
  rename, code actions and formatting.

Notes still edit source in a plain textarea, several announced LSP features
are never used, and extensions have not started.

## Phases

| # | Phase | Effort | Status |
|---|-------|--------|--------|
| 1 | [More language-server features](./phase-01-lsp-features.md) | 3d | Pending |
| 2 | [Whole-note source mode on the code view](./phase-02-source-mode-on-code-view.md) | 4d | Pending |
| 3 | [Editor engine follow-ups](./phase-03-engine-follow-ups.md) | 3d | Pending |
| 4 | [Extensions from Open VSX](./phase-04-open-vsx.md) | 4d+ | Pending |

## Sources

| Open item | Where it is recorded |
|---|---|
| Language servers, more | PLAN.md phase 4.6; `monk-lsp/src/client.rs:427-456` announces what is never asked |
| Whole-note source mode on the code view | PLAN.md phase 4.6; supersedes [desktop app gaps phase 2](../261209-0653-desktop-app-gaps/phase-02-source-mode-colours.md) and closes "Several cursors in source mode" and "Syntax colours in whole-note source mode" (phase 4.5) |
| Editor engine follow-ups | PLAN.md phase 4.5 (partial) |
| Code blocks in notes coloured by syntect, not tree-sitter | `monk-editor/src/highlight.rs` |
| Extensions, TextMate grammars | PLAN.md phase 4.6; ADR 0027 |

## Done means

- fmt, clippy and test green. `monk-lsp`'s rust-analyzer test is run (not
  skipped) on a machine that has it.
- Each feature checked in the running app (`/run`), as phase 4.6's items
  were.
- `docs/code-editor.md`, `docs/app.md` and PLAN.md change with the code.

## Success criteria

- [ ] PLAN.md phases 4.5 and 4.6: every editor item ticked, or marked partial with what is left
- [ ] `docs/code-editor.md`'s "Not there yet" is empty or names only extensions' later parts
