# 0009. The desktop app is Rust: Dioxus over the system webview, with a block editor

- Status: Accepted. Its consequences for source mode (no Vim, undo,
  colours or cursors there) are superseded by
  [ADR 0023](0023-rust-editor-engine.md).
- Date: 2026-12-08

## Context

Phase 4 needs a desktop app. PLAN.md had pencilled in Tauri 2 with a
TypeScript front end on CodeMirror 6, and a first version was started that
way (`app/`: CodeMirror, a Tauri `invoke` bridge, about 3k lines of
TypeScript). That splits the logic in two: what a block is, how a move or
"turn into" changes the text, how a link resolves and what the slash menu
offers would exist in TypeScript next to the Rust that indexes the same
notes, with two test suites and a JSON bridge between them. It also means a
Node toolchain (bun, tsc, a bundler) in a Rust workspace, and a page that
loads a few hundred kilobytes of JavaScript.

Monk's editing model is simpler than a general code editor. A note is shown
as a column of Markdown blocks. Every block is rendered except the one being
edited, which is plain Markdown source (as in Obsidian's live preview, at
block grain). A plain `<textarea>` can edit that source; CodeMirror is not
needed for it.

## Decision

- The app is the `monk-app` binary (crate `monk-desktop`), written with
  **Dioxus 0.7 desktop**. Dioxus draws into the system webview (WebKitGTK,
  WKWebView, WebView2) through `wry`, the same webview layer Tauri uses.
  There is no TypeScript and no bundler.
- **All logic is Rust, in GUI-free crates:**
  - `monk-app`: vault state, saves, views, capture, watching. It is the
    single writer of the harness graph while the app runs.
  - `monk-editor`: blocks, block moves, rendering to a node tree, the slash
    menu, triggers, fuzzy matching.
  - `monk-desktop` only draws signals and forwards events.
- **The page loads nothing.** The stylesheet is compiled in; a CSP allows
  only Dioxus's own interpreter and its loopback websocket, plus `data:`
  images made by Rust from vault files. Navigation is refused; web links
  open in the system browser. Note text is inserted as text nodes, never as
  HTML.
- **JavaScript is limited to two fire-and-forget calls** in `bridge.rs`:
  1. Replace a range of the editing textarea, then fire `input`.
  2. Give focus back to the window.

  Neither returns a value: `eval` results can be lost in Dioxus desktop 0.7.
- **While a block is edited, the textarea is the source of truth.** It is
  uncontrolled, so a re-render can never undo a keystroke. Rust reads each
  `input` event and works out the caret from the change. A completion is
  applied inside the page and comes back as an `input` event.
- Editor saves keep [ADR 0005](0005-vault-edits-are-reviewed-patches.md)'s
  guarantees without a review step, because the user is typing the change
  themselves:
  - writes are hash-checked and atomic;
  - an edit made outside the app is reloaded when the note is clean, and is
    a conflict the user resolves when it is not;
  - the replaced version goes to history first
    ([ADR 0008](0008-history-snapshots.md)).
- One window per vault, enforced by a lock file (`.monk/app.lock`).

## Consequences

- One language and one test suite. The editor's behaviour is
  unit-tested in `monk-editor`, and the components are rendered to HTML in
  tests (`dioxus-ssr`) without a window.
- We give up CodeMirror's features:
  - source-mode syntax highlighting;
  - Vim mode;
  - multiple cursors;
  - large-file performance.

  Vim mode and syntax highlighting move to "later" in the parity table. If
  they become important, a highlighted source mode can come back as a
  Rust-side tokenizer.
- The Tauri items in PLAN.md change:
  - `monk://` deep links, a tray icon and a global capture hotkey need
    Dioxus or `tao` equivalents (`tao` is the windowing library under
    `wry`), not Tauri plugins;
  - mobile, if it comes, is Dioxus mobile rather than Tauri mobile.
- On Linux the app needs the WebKitGTK and GTK development packages to
  build (see [docs/app.md](../app.md)).
- The TypeScript prototype in `app/` was never committed and has been
  deleted.
