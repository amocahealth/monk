---
title: "Desktop app gaps"
description: "Close the items docs/app.md lists as not there yet: the global capture key on Wayland, syntax colours in source mode, and several vaults in one window."
status: pending
priority: P2
effort: "7.5d"
branch: phase-5-sync-publish
tags: [feature, desktop, rust]
blockedBy: []
blocks: []
created: 2026-12-09
---

# Desktop app gaps

## Overview

Close the items docs/app.md lists as not there yet: the global capture key on
Wayland, syntax colours in source mode, and several vaults in one window.

The fourth item on that list, `monk://` registration on macOS and Windows,
is in [packaging and releases](../261209-0653-packaging-and-releases/plan.md)
because it needs an app bundle.

## Phases

| # | Phase | Status |
|---|-------|--------|
| 1 | [Global capture key on Wayland](./phase-01-wayland-capture-key.md) | Pending |
| 2 | [Syntax colours in source mode](./phase-02-source-mode-colours.md) | Pending |
| 3 | [Several vaults in one window](./phase-03-several-vaults-per-window.md) | Pending |

## Rules that bind every phase (CLAUDE.md)

- Logic goes in `monk-app` or `monk-editor`, unit-tested without a GUI;
  `monk-desktop` components only draw state and forward events.
- Text fields stay uncontrolled (`initial_value`, read in `oninput`).
- The only JavaScript is `monk-desktop/src/bridge.rs`; the stylesheet stays
  compiled in and ASCII-only; the CSP is unchanged.
- UI tests with `dioxus-ssr` in `monk-desktop/src/ui/tests.rs`.

## Done means

- fmt, clippy `-D warnings` and `cargo test` green; graph tests not skipped.
- docs/app.md updated and its "Not there yet" list shortened in the same commit.
- Phase 3 does not start before its ADR is accepted.

## Success criteria

- [ ] The capture key works in a GNOME or KDE Wayland session where the portal exists, and the fallback message is unchanged elsewhere
- [ ] Source mode colours Markdown and fenced code without losing keystrokes
- [ ] ADR 0020 decided; if accepted, one window holds several vaults
