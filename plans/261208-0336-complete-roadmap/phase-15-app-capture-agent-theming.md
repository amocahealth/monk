---
title: "Phase 15: Tray capture, agent panel, CSS snippets (PLAN.md phase 4, capture + agent)"
status: in-progress
priority: P2
effort: "4d"
dependencies: [10, 14]
---

# Phase 15: Tray capture, agent panel, CSS snippets (PLAN.md phase 4, capture + agent)

## Goal

Capture from anywhere with a tray icon and a global hotkey. Talk to the agent
in a side panel with streaming answers, citations and a diff-approval queue.
Style the app with local CSS snippets. Then check phase 4's exit criteria.

## PLAN.md items covered

- Tray icon and global capture hotkey (`[app] capture_hotkey`)
- Agent side panel (streaming, citations, approval queue)
- CSS snippets in `.monk/snippets/`
- Phase 4 exit criteria

## Context

- Tray and global hotkey crates (`tray-icon`, `global-hotkey`) are scouted for
  Wayland limits. A global hotkey on Wayland may need the portal. Document the
  fallback (the desktop shortcut → `monk capture` already works).
- The agent panel uses phase 10's `monk-agent`. The approval queue applies
  through the same approval module (one code path for CLI and app).
- Snippets are user CSS injected as `<style>` text. The CSP must still forbid
  remote URLs, and snippets with `url(http` or `@import` are refused.

## Files

- Modify: `crates/monk-desktop/src/main.rs` (tray, hotkey), `ui/agent.rs` (new), `ui/settings` (snippet toggles)
- Modify: `crates/monk-app/src/lib.rs` (snippet loading and validation; an agent session facade)
- Modify: `crates/monk-core/src/config.rs` (`capture_hotkey`, enabled snippets)
- Docs: `docs/app.md`, `docs/configuration.md`

## Steps

1. Tray + hotkey with platform fallbacks.
2. Agent panel: streaming tokens via a channel, citations as links, and a queue of pending proposals with diff/approve/reject.
3. Snippets: list `.monk/snippets/*.css`, toggle them, validate them (no remote URLs, no `@import`).
4. Exit check: run the app on the example vault and on a real vault for daily
   use, then open the vault in Obsidian (manual check). Record it in the plan
   report. If no human session is possible, record what was automated
   (open/edit/save/reopen with `dioxus-ssr` and the end-to-end save path) and
   what still needs a human.

## Tests

- Snippet validator unit tests.
- An agent panel state-machine test over phase 10's mock server.

## Success criteria

- A capture from the hotkey lands in the inbox/daily note through the existing capture path.
- An agent edit is applied only from the approval queue.

## Todo

- [x] Tray + global hotkey (+ Wayland fallback docs): `ui/system.rs`, `monk_app::commands::global_hotkey`, `[app] tray`
- [x] Agent side panel
- [x] CSS snippets with validation
- [ ] Phase 4 exit-criteria check recorded (a week of daily use: needs a person)
- [x] Docs + PLAN.md ticks
