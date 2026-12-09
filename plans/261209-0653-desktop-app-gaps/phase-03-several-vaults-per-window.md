---
phase: 3
title: "Several vaults in one window"
status: pending
priority: P3
effort: "4d"
dependencies: []
---

# Phase 3: Several vaults in one window

## Goal

Decide whether one window may hold several vaults (AnyType's spaces in one
window), and build it if the decision is yes.

## Current state (audit 2026-12-09)

- One window per vault: `crates/monk-desktop/src/session.rs:26` takes
  `.monk/app.lock`; each window owns its vault's `relate serve` (ADR 0014).
  The vault switcher opens other vaults in windows of their own (docs/app.md
  "Vaults").
- Long-term memory already spans vaults (`monk promote`, `monk recall`).

## Decision first

**ADR 0020, several vaults per window.** Options:
- Keep one window per vault (works today; simplest; the OS window switcher
  is the space switcher).
- One window, one vault shown at a time, with a vault rail like AnyType's
  space bar. The window owns a session per open vault (each with its own
  lock and `relate serve`) and switches between them.
- One window with tabs from several vaults side by side. Every tab, pane,
  search and graph view must then say which vault it belongs to.

Weigh memory per open vault (a `relate serve` each), what a deep link or the
capture key should target, and how `workspace.json` (per vault today) is
kept. Recommendation to check: the vault rail, one vault visible at a time.

## Steps (if accepted)

1. `monk-app`: a `Sessions` set keyed by vault root; open, switch, close;
   each keeps its own lock and graph server. Unit tests without a GUI.
2. `monk-desktop`: a vault rail in the sidebar; switching swaps the
   `Session` context; each vault keeps its own tabs and layout.
3. Deep links and the capture key go to the vault the link names, or the
   visible one.
4. Closing a vault in the rail stops its `relate serve` and releases its lock.
5. Docs: docs/app.md "Vaults"; drop the line from "Not there yet".

## Tests

- Unit: two sessions open; a save in one never touches the other; closing
  releases the lock (a second process can then open it).
- `dioxus-ssr`: the rail lists open vaults and marks the visible one.

## Todo

- [ ] ADR 0020
- [ ] Sessions set in monk-app
- [ ] Vault rail
- [ ] Deep links and capture routed per vault
- [ ] Docs
