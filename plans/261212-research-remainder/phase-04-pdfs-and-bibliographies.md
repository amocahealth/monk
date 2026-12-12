---
phase: 4
title: "From PDFs to citations"
status: pending
priority: P2
effort: "3d"
dependencies: [1]
---

# Phase 4: From PDFs to citations

## Goal

A highlight in a PDF becomes a `Claim` or `Evidence` note that points back
to its source and page. Exported and published notes carry a formatted
bibliography, with no network.

## Current state (audit 2026-12-12)

- **PDF highlights:**
  - The app's PDF viewer saves highlights to a sidecar note. They are typed
    in, because the webview reports no selection (`docs/app.md`, PDFs).
  - The sidecar is a plain note, with no type and no link to a `Source`.
- **Citations in output:**
  - `monk export` and `monk publish` render through `monk_editor::render`
    (`monk-publish`).
  - A `[@key]` prints as written; there is no bibliography.

## Steps

1. **Highlight → note:**
   - From a highlight in the sidecar, **Make a claim** or **Make evidence**
     plans a new note from the pack's template, with `sources: [[Source]]`,
     `page`, and the quoted text.
   - The sidecar line links to the new note.
   - A reviewed `FileOp::Put`; the logic lives in `monk-app`.
2. **ADR first (next free number): the citation formatter.** Options:
   - `hayagriva` (Rust; CSL support);
   - a small formatter for two or three bundled styles (APA, Chicago
     author-date, Vancouver).

   Styles are bundled, never fetched.
3. **Bibliography in output:**
   - `monk export <NOTE>` and `monk publish` render each `[@key]` as an
     in-text citation and append a References section built from the cited
     `Source` notes.
   - `[publish] csl = "apa"` and `monk export --csl` pick the style.
   - Unknown keys stay as written.
4. **Docs:** `research.md` (Writing), `cli.md`, `configuration.md`.

## Tests

- A highlight becomes a `Claim` with its source and page; the sidecar links
  it.
- An exported note with three citations has a sorted References section in
  each bundled style. A published page has no `https://`.

## Success criteria

- [ ] PLAN.md phase 7: "PDF highlights" and "Bibliographies" ticked
- [ ] The ADR is accepted and indexed
