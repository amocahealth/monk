---
phase: 2
title: "Whole-note source mode on the code view"
status: pending
priority: P2
effort: "4d"
dependencies: []
---

# Phase 2: Whole-note source mode on the code view

## Goal

Ctrl/Cmd+E source mode in a note uses the engine-drawn code view, with
Markdown colours, several cursors and find and replace. Vim keeps working.

## Current state (audit 2026-12-12)

- **Notes:** source mode is still one `<textarea>` over
  `monk_editor::source::Source` (`monk-desktop/src/ui/editor.rs:303-352`,
  `actions/source.rs`). Vim drives it through `vim::drive` on a copy of the
  text.
- **Code files:** they use the code view over `CodeEditor`, with gutter,
  carets, the visible lines only, and `InputSync` for input methods,
  clipboard and IME.
- **What blocks the move:** the code view has no Vim. PLAN.md phase 4.6
  says "needs Vim on `CodeEditor`".
- **Colours:** tree-sitter Markdown (with injected code) already colours
  regions in the engine (`engine/syntax.rs`).

## Steps

1. **Vim on `CodeEditor`.** Run the existing `vim` keymap against the
   engine's rope and cursors instead of a `String` copy. This is also the
   "Vim on the rope" follow-up in phase 3. Normal, visual and insert modes;
   `u` is the engine's undo, and `cw` plus the typed text is one step
   (as today).
2. **Notes in the code view:** a Markdown language entry whose highlights
   come from `engine/syntax.rs`. Note-specific keys (`[[` completion,
   formatting toggles once phase 3 lands) are wired in, and the save path
   is the note's: hash-checked, with history.
3. **Remove the textarea source mode.** Keep the live-preview block editor
   as it is.
4. **Supersede** [desktop app gaps phase 2](../261209-0653-desktop-app-gaps/phase-02-source-mode-colours.md)
   and tick PLAN.md 4.5's "Syntax colours" and "Several cursors".

## Tests

- Vim property tests on `CodeEditor` (every command, CRLF, Unicode), as the
  engine's tests do today.
- `dioxus-ssr`: a note in source mode renders the code view.
- In the app: type, Vim `ciw`, Ctrl+D on three matches, undo. Screenshot.

## Success criteria

- [ ] PLAN.md 4.6 "Whole-note source mode on the code view" ticked
- [ ] PLAN.md 4.5 "Syntax colours in whole-note source mode" and "Several cursors in source mode" ticked
