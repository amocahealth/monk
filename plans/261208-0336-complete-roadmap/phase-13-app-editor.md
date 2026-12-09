---
title: "Phase 13: App editor completion (PLAN.md phase 4, editor)"
status: completed
priority: P2
effort: "6d"
dependencies: [3, 4, 6, 12]
---

# Phase 13: App editor completion (PLAN.md phase 4, editor)

## Goal

The editor covers the rest of everyday Obsidian writing:
- typed property editing
- rendered math, Mermaid and highlighted code
- table editing
- every embed kind and ` ```base ` blocks
- whole-note source mode and Vim mode
- hover previews

## PLAN.md items covered

- Property autocomplete and typed property editor
- Render math/Mermaid/code; table editor; note/heading/block/PDF/audio/video embeds; ` ```base ` blocks
- Whole-note source mode; Vim mode
- Hover page preview

## Context

- Logic goes in `monk-editor`/`monk-app`; `monk-desktop` only draws.
- Text fields stay uncontrolled (`initial_value` + `oninput`).
- The only JavaScript is `bridge.rs`.
- Property types come from phase 3. Block embeds come from phase 6 (`Block`
  nodes). ` ```base ` evaluation comes from phase 4.
- Media embeds load through the app's local asset handler, never `file://` URLs
  that escape the vault.

## Files

- Modify: `crates/monk-editor/src/{render.rs,blocks.rs,slash.rs}`, new `table.rs`, `vim.rs`, `props.rs`
- Modify: `crates/monk-app/src/lib.rs` (property suggestions by type; `set_property` already exists)
- Modify: `crates/monk-desktop/src/ui/*` (property panel, table grid, hover popover, source-mode toggle), `bridge.rs` only if a key binding needs it
- Docs: `docs/app.md`, `docs/parity.md` status

## Steps

1. Scout `render.rs` and the desktop UI modules. List each embed kind and how it renders today.
2. Typed property editor: widget per type (text, number, checkbox, date, datetime, list, link with `[[` autocomplete). Writes go through `App::set_property`.
3. Hook the phase 12 renderers into live preview.
4. Table editor model: parse a GFM table → grid ops (add/remove row/column, align, cell edit) → serialize. Round-trip tests.
5. Embeds: `![[Note]]`, `![[Note#Heading]]`, `![[Note#^id]]`, PDF/audio/video via the asset handler, ` ```base ` rendered by the phase 4 evaluator.
6. Whole-note source mode (one textarea, still hash-checked on save).
7. Vim mode: ADR 0009 gave up CodeMirror's Vim and moved it to "later". It
   comes back here as Rust code, which ADR 0009 allows ("can come back as a
   Rust-side ..."), so no new ADR is needed; update the parity row. A modal key model in `monk-editor` (normal/insert/visual, motions `hjkl w b e 0 $ gg G`, operators `d c y p`, `u`, `.` where feasible), unit-tested as a state machine.
8. Hover preview: resolved target → first N blocks, rendered as text.

## Tests

- `monk-editor` unit tests for table round trips, embed resolution and Vim state transitions.
- `dioxus-ssr` snapshots for the property panel, table and hover.

## Success criteria

- Every embed in `examples/vault` renders, or shows a clear "not found".
- Table edits round-trip byte-identically when nothing changed.

## Todo

- [x] Scout render/embeds
- [x] Typed property editor + autocomplete
- [x] Math / Mermaid / code rendering wired in
- [x] Table editor
- [x] All embed kinds + base blocks
- [x] Whole-note source mode
- [x] Vim mode
- [x] Hover preview
- [x] Docs + PLAN.md ticks

## Outcome

Built 2026-12-08:
- Embeds and assets: `monk-app` `embed.rs` (resolver, previews, excerpts) and `assets.rs` (the media server, range-aware, serving only shared files by number), with the desktop `monkfile:` protocol and CSP.
- Typed property fields and suggestions: `monk-app/src/props.rs`.
- Grid editor over `monk-editor/src/table.rs`.
- Vim keys: `monk-editor/src/vim.rs`, wired into the whole-note source mode (Ctrl/Cmd+E, `[app] vim`).
- Hover popover.
- ` ```base ` blocks through `App::base_in`.
- Block ids are hidden in rendering.

Deviations, and why:

- **Property logic is in `monk-app/src/props.rs`, not `monk-editor`.** It
  needs JSON values, the vault schema and dates, which `monk-editor` does not
  depend on.
- **Autocomplete is the input's native suggestion list**, fed from Rust and
  completed per list item. That keeps the "no JavaScript but bridge.rs"
  rule.
- **Vim owns the caret in Normal and Visual mode.** The page reports only
  clicks and arrow keys through a hidden field, because `eval` results can be
  lost in Dioxus desktop 0.7.
- **Not checked by eye:** video and audio seeking over `monkfile:` and the
  PDF `<object>` in WebKitGTK. The handler's range answers are unit-tested,
  and the app starts cleanly headless (Xvfb). Where a webview cannot show a
  PDF inline, the `<object>` falls back to a link.
