---
title: Plan refresh and four follow-on plans
date: 2026-12-09
summary: "Re-audited roadmap phases 16-19 against the code, and planned the open work no phase covered: open items, packaging, app gaps, review and digests"
---

# Plan refresh and four follow-on plans

## What happened
- Tray icon and global capture key (commit de899a5) were built but left
  unticked, and their docs were not written. Ticked them in PLAN.md and wrote
  the docs (app.md, configuration.md, parity.md). Phase 15 is built; only
  the phase 4 exit check (a week of daily use) is left, and it needs a person.
- Re-audited phases 16-19 (`Current state (audit 2026-12-09)`). The one finding
  that changes the work: `monk-publish` already renders through
  `monk_editor::render` and depends on `monk-editor`, where
  `math::to_mathml`, `mermaid::to_svg` and `highlight::highlight` live. So
  math and Mermaid in published pages only need wiring up, not new renderers.
- Also found: the app's Settings edits `git.auto_commit_minutes`, but the
  app has no `monk-git` dependency, so nothing acts on it while the app runs.

## New plans
- `261209-0653-close-open-roadmap-items`: the phase 1 tie-break (find
  Obsidian's rule with a test vault; `Resolver::resolve` takes no source note
  today), promotion suggestions (default stays "nothing"), evidence for the
  phase 3 and 4 exits, and stale parity rows.
- `261209-0653-packaging-and-releases`: bundles, `monk://` on macOS and
  Windows, a release workflow (it must reuse ci.yml's manual SHA-256
  checkout). ADR 0017 on how `relate` ships.
- `261209-0653-desktop-app-gaps`: the capture key on Wayland via the portal,
  source-mode colours (textarea over a coloured `<pre>`, scroll sync in
  bridge.rs), several vaults per window (ADR 0020).
- `261209-0653-review-and-digests`: spaced repetition (ADR 0018: the
  Obsidian plugin's in-note format vs `.monk/review/`), digests (ADR 0019:
  local first), and chat, which is blocked by roadmap phase 17.

## Open
- ADRs 0017-0020 are reserved, not written.
- PLAN.md gained "Phase 4.5: Distribution and app polish" to track the
  packaging and app-gap items.
