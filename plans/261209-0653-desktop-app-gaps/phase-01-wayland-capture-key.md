---
phase: 1
title: "Global capture key on Wayland"
status: pending
priority: P2
effort: "1.5d"
dependencies: []
---

# Phase 1: Global capture key on Wayland

## Goal

On Wayland desktops that offer the XDG GlobalShortcuts portal, the capture
key works as it does on X11, macOS and Windows.

## Current state (audit 2026-12-09)

- `crates/monk-desktop/src/ui/system.rs` registers `[app] capture_hotkey`
  through dioxus-desktop's `create_shortcut` (the `global-hotkey` crate).
  That reaches only X11 windows on Wayland; the app shows an error and goes
  on. `monk capture` on a desktop shortcut is the documented fallback
  (docs/app.md, quick capture).
- `monk_app::commands::global_hotkey` turns the setting into the
  `global-hotkey` form and is unit-tested.

## Steps

1. Check which desktops implement `org.freedesktop.portal.GlobalShortcuts`
   at the versions current today, and whether the `ashpd` crate's binding is
   stable. Record the answer in docs/app.md.
2. Detect Wayland (`WAYLAND_DISPLAY` set, `XDG_SESSION_TYPE=wayland`). There,
   bind through the portal instead of `create_shortcut`: create a session,
   ask for one shortcut (`monk-capture`) with the preferred trigger from
   `capture_hotkey`, and call `summon` on `Activated`.
3. The portal lets the desktop (and the user) choose the final key. Show
   the key it granted in Settings, read-only.
4. Keep every failure non-fatal with the reason, as today.
5. Translating `capture_hotkey` to the portal's trigger syntax goes in
   `monk_app::commands`, next to `global_hotkey`, with unit tests.

## Tests

- Unit: trigger translation (`Mod+Alt+Space` → the portal's
  `CTRL+ALT+space` form) and refusals.
- Manual: a GNOME and a KDE Wayland session (or whichever has the portal),
  recorded in `reports/`.

## Todo

- [ ] Portal support checked and recorded
- [ ] Portal binding on Wayland
- [ ] Granted key shown in Settings
- [ ] Docs: drop the Wayland line from "Not there yet" where the portal exists
