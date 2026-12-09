---
phase: 2
title: "Deep-link registration on every platform"
status: in-progress
priority: P2
effort: "1d"
dependencies: [1]
---

# Phase 2: Deep-link registration on every platform

## Goal

Installing a bundle registers `monk://`, and a link opens the right vault and
note whether or not the app is already running.

## Current state (audit 2026-12-09)

- Links are parsed and checked in `crates/monk-app/src/deeplink.rs` (known
  vaults only, no `..`, no hidden folders, no symlinks out of the vault).
- Linux: `packaging/linux/monk.desktop` declares
  `MimeType=x-scheme-handler/monk;` (tested in `monk-desktop/src/main.rs:213`);
  the user installs it by hand (docs/app.md "Deep links").
- macOS and Windows: only `monk-app 'monk://open?...'` as an argument works.
- `deeplink.rs` has no handling for a link that arrives while a window
  already has the vault open (`.monk/app.lock`); find out what happens today
  before adding anything.

## Steps

1. Linux: the .deb installs `monk.desktop` and runs `update-desktop-database`;
   the AppImage documents the `xdg-mime` line.
2. macOS: `CFBundleURLTypes` with scheme `monk` in the bundle's Info.plist.
   macOS delivers the URL as an "open URL" event, not an argument: check how
   dioxus-desktop 0.7 / tao surfaces it (tao `Event::Opened { urls }`) and
   route it into the existing `deeplink` parser.
3. Windows: the installer writes `HKCU\Software\Classes\monk` (`URL Protocol`,
   `shell\open\command` = `"<path>\monk-app.exe" "%1"`); the uninstaller
   removes it.
4. Already running: a second launch with a link hands it to the window that
   holds the vault (for example through a small file or socket under
   `.monk/`), then exits. Keep the known-vaults check on the receiving side.
5. Docs: docs/app.md "Deep links" per platform; drop the registration line
   from "Not there yet".

## Tests

- Unit: the macOS/Windows entry points pass the URL to `deeplink` unchanged.
- Unit: a forwarded link for an unknown vault is refused by the receiver.
- Manual per platform: a link from a browser opens the note, with the app
  closed and with it open.

## Todo

- [x] Linux handler installed by the .deb (desktop entry with `MimeType=x-scheme-handler/monk;`, dpkg triggers update the desktop database)
- [x] macOS Info.plist (`deep-link-protocols` in `[package.metadata.packager]` writes `CFBundleURLTypes`) + open-URL event (`Config::with_custom_event_handler` → `links::on_event`; the vault window follows it, the welcome window hands it to a new `monk-app` and closes)
- [x] Windows registry entries (cargo-packager's NSIS template writes `Software\Classes\monk` with `"monk-app.exe" "%1"` and removes it on uninstall)
- [x] Forward a link to a running window: a `monk-app` whose vault is held (`OpenError::InUse`) leaves the link in `<config>/app-links/<vault key>/` (`monk_app::handoff`) and exits; the window polls every 400 ms and re-checks it with `deeplink::route`
- [x] Docs (docs/app.md "Deep links"; "Not there yet" no longer lists registration)
- [ ] Manual: a browser link on macOS and on Windows, app closed and open

## What happened before (finding)

A second launch for an open vault failed on `.monk/app.lock` and showed the
welcome screen with "already open in another Monk window"; the link was lost.

## Evidence (2026-12-09, Linux/Wayland)

- Window 1 on a copy of `examples/vault` (isolated `MONK_CONFIG_DIR`);
  `monk-app 'monk://open?vault=demo2&note=Projects/Monk'` exited 0 after
  0.54 s, window 1 opened `Projects/Monk.md` (its `workspace.json`), and the
  inbox was empty afterwards. No `monk-app` or `relate serve` was left.
- `cargo packager --formats app` on Linux: Info.plist has
  `CFBundleURLTypes` with scheme `monk`, role Viewer.
- Unit: `links::tests` (an `Event::Opened` reaches the window unchanged),
  `deeplink::tests::a_window_routes_links_for_its_own_vault_and_others`
  (unknown vaults and bad notes refused by the receiver), `handoff::tests`.
