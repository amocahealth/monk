---
phase: 2
title: "Memory page and Promote in the app"
status: pending
priority: P1
effort: "2d"
dependencies: [1]
---

# Phase 2: Memory page and Promote in the app

## Goal

From the app you can see what long-term memory holds, back it up, and
promote the open note, without the terminal.

## Current state (audit 2026-12-12)

- **Settings pages:** `monk_app::settings::Section` (`monk-app/src/settings.rs:17-37`)
  is General, Editor, Graph, AI, Embeddings, Git, Appearance, Code and
  About. There is no Memory page.
- **`monk-app` dependencies:** it already depends on `monk-memory`
  (`Cargo.toml`). The concept pane reads memory to show a concept in other
  vaults (`monk-app/src/bridges.rs`).
- **Status:** `monk_memory::store::status` (`store.rs:123`) returns each
  vault's counts. The CLI's `memory status` adds the last backup time.

## Steps

1. **`monk-app`:**
   - `MemoryView`: store path, vaults with promoted and archived counts and
     the last promote, the last backup, and whether a backup is configured
     and where its password comes from (phase 1).
   - Actions: `plan_promote(scope)` returns the same dry-run report as the
     CLI, and `apply_promote`. `backup_now` runs on a thread, reports
     progress, and is refused with no Neo4j configured.
2. **Settings › Memory** (`Section::Memory`):
   - Shows that view, plus `[memory]` keys: `vault`, `bodies`, `allow_remote`
     and scopes. The keys are saved as part of the usual reviewed diff.
   - **Back up now** and **Make a snapshot** buttons.
   - **Open the store's folder**.
3. **Promote in a note's menu:**
   - **Promote to long-term memory…** shows the dry run (new, updated, kept)
     and promotes on **Promote**.
   - A promoted note shows a small badge in its properties area.
4. **Docs:** `app.md` (Settings, the note menu), `memory.md` (In the app).

## Tests

- `monk-app` unit tests for `MemoryView` and plan/apply on a temporary data
  folder (needs `relate`, else skip).
- `dioxus-ssr` tests for the page and the menu entry.

## Success criteria

- [ ] PLAN.md "Long-term memory in the app" ticked
- [ ] `docs/app.md`'s "Not there yet" no longer lists it
