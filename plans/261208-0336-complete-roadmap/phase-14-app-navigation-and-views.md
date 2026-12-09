---
title: "Phase 14: App navigation and views (PLAN.md phase 4, navigation + views)"
status: completed
priority: P2
effort: "8d"
dependencies: [4, 8, 12, 13]
---

# Phase 14: App navigation and views (PLAN.md phase 4, navigation + views)

## Goal

The app navigates like Obsidian:
- command palette, hotkeys, tabs, splits, workspaces, all panes and widgets

It shows every view:
- base cards, list, board and calendar views with cell edits
- a Cypher-driven graph view
- a canvas editor
- a PDF viewer with highlights

## PLAN.md items covered

- Command palette, customizable hotkeys
- Tabs, split panes, stacked tabs, saved workspaces
- Panes: outgoing links, unlinked mentions, outline, tags, bookmarks, history
- Sidebar widgets: favourites, recent, pinned bases
- Base views (cards/gallery, list, board, calendar) with cell edits
- Graph view driven by Cypher (reusing `monk-view` layouts)
- Canvas editor (JSON Canvas)
- PDF viewer with sidecar highlights

## Context

- Workspace layout lives in `.monk/workspace.json` and bookmarks in
  `.monk/bookmarks.toml` (parity doc). These are Monk files, not vault notes, so
  they are written directly. CLAUDE.md limits only vault-file writes.
- Board and calendar are phase 4's view kinds, already modelled headless.
- Canvas comes from phase 8's parser/serializer. Canvas edits on a `.canvas`
  file go through `apply_patch` (it is a vault file).
- PDF rendering: scout for a pure-Rust option (e.g. `pdfium` bindings need
  native libs) vs the webview's built-in PDF viewer through the asset handler.
  The choice goes into `docs/app.md`.

## Files

- Create in `monk-app`: `commands.rs` (registry + hotkeys), `layout.rs` (tabs/splits/workspaces model), `bookmarks.rs`, `recent.rs`
- Modify: `crates/monk-desktop/src/ui/*` (palette, tab strip, split container, panes, widgets, board/calendar/cards/list, graph, canvas, pdf)
- Modify: `crates/monk-view` (expose layouts as data for live feeding)
- Docs: `docs/app.md`, `docs/configuration.md` (hotkeys), parity statuses

## Steps

1. Command registry, with every existing action registered. Palette fuzzy search reuses `monk-editor::fuzzy`. Hotkeys go in `[app.hotkeys]`, with conflict detection.
2. Layout model: tabs, splits, stacked tabs; save/restore `.monk/workspace.json`; named workspaces.
3. Panes: outgoing links, unlinked mentions (phase 6 headless function), outline (phase 6), tags, bookmarks, history (`.monk/history/`, restore through the reviewed path).
4. Widgets: favourites (bookmarks), recent, pinned bases.
5. Base views: cards/gallery, list, board (drag between groups = a property patch), calendar (by a date property). Cell edits → `set_property`.
6. Graph view: Cypher filter box (read-only handle), with layouts fed live from `monk-view` and the CSP kept.
7. Canvas editor: move/resize cards, edges, groups → serialize → patch.
8. PDF viewer + highlights saved to the sidecar note `<pdf>.highlights.md` (create-if-absent `FileOp`).

## Tests

- Unit tests for the command registry, hotkey conflicts, layout serialization round trip, and board-drag → patch.
- `dioxus-ssr` snapshots for each pane and view.

## Success criteria

- Every action reachable from the palette.
- A workspace survives an app restart.
- A board drag changes exactly one frontmatter key.

## Todo

- [x] Command palette + hotkeys
- [x] Tabs / splits / stacked / workspaces
- [x] Six panes
- [x] Sidebar widgets
- [x] Base views: cards, list, board, calendar + cell edits
- [x] Cypher graph view
- [x] Canvas editor
- [x] PDF viewer + highlight sidecar
- [x] Docs + PLAN.md ticks

## Outcome

Built 2026-12-08:
- Commands and hotkeys: `monk-app/src/commands.rs` (registry, `[app.hotkeys]`, conflicts) and the palette.
- Panes and widgets: `monk-app/src/panes.rs` (outgoing, mentions, history with restore, bookmarks, recent files, `Workspace`).
- Tabs, splits, stacked tabs and named workspaces: `monk-app/src/layout.rs`, `ui/layout.rs`. The layout is saved in `.monk/workspace.json` and restored at start.
- Base views: `monk-app/src/views.rs` (cell edits, board moves, month grid) and `ui/views.rs`.
- Graph view: `monk-app/src/graph.rs` (read-only, time-limited queries; saved `[queries]` by name), `monk-view/src/layout.rs` (deterministic force layout), and `ui/graph.rs` (SVG).
- Canvas editor: `monk-app/src/canvas.rs` (edit operations, hash-checked save) and `ui/canvas.rs`.
- PDF viewer and sidecar highlights: `monk-app/src/pdf.rs`, `ui/pdf.rs`.

Deviations, and why:

- **No `layout.rs`/`bookmarks.rs`/`recent.rs` split as listed.** Bookmarks,
  recent files and the workspace file share `panes.rs`; only the layout model
  got its own module.
- **Splits are one level** (all panes side by side, or all stacked). That
  covers "split right" and "split down" without a tree of splits.
- **The graph is laid out in Rust, not by `map.html`'s script.** The app's
  only JavaScript is `bridge.rs`, so `monk-view` computes positions and the
  app draws plain SVG.
- **Inactive panes and stacked columns are read-only previews.** The editor
  state (edit region, completion, Vim, save status) is for one note; a
  click brings a preview forward into the editor.
- **PDF highlights are typed in.** The webview's PDF viewer reports no
  selection. The sidecar is `x.highlights.md` for `x.pdf`.
- **Opening a vault now waits up to 0.5 s for its lock.** A process another
  thread was starting can hold a copy of the lock for a moment.
- **Not checked by eye:** board drag and drop, canvas dragging and zoom, and
  the PDF `<object>` in WebKitGTK. Each view renders in `dioxus-ssr` tests,
  the edits are unit-tested in `monk-app`, and the app starts headless
  (Xvfb) with a split layout, the graph tab and a canvas open.
