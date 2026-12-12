---
phase: 1
title: "Files opened from the file list"
status: pending
priority: P2
effort: "1d"
dependencies: []
---

# Phase 1: Files opened from the file list

## Goal

Every file in the explorer opens as something useful. Audio and video play.
Unknown files show their size and type, with **Open in default app**.

## Current state (audit 2026-12-12)

- `open_path` (`monk-desktop/src/actions/mod.rs:205-220`) makes a
  `View::Other` for anything that is not a note, image, PDF, canvas, base
  or text file. `ui/panels.rs:451` draws it as "{path} can't be shown here
  yet."
- Audio and video already play when embedded in a note, through the media
  asset server (`monk-app` assets, the `monkfile:` protocol).
- `.ipynb`, CSV and Parquet previews belong to
  [research remainder phase 2](../261212-research-remainder/phase-02-lab-data.md).

## Steps

1. **Views for audio and video:** reuse the embed markup, full width, with
   the file name as the title.
2. **`View::Other`:** shows size, modified time and type, and
   **Open in default app** (the OS opener the app already uses for links).
   No more "can't be shown".
3. **CSV opens as text** in the code view until research phase 2 adds the
   table view.
4. **Docs:** `app.md` (the Images and files bullet; "Not there yet").

## Tests

- `dioxus-ssr`: an `.mp3` path renders an `<audio>` element with the asset
  URL; an unknown extension renders the file panel, not the old message.

## Success criteria

- [ ] No "can't be shown here yet" left in `monk-desktop`
