---
title: "Packaging and releases"
description: "Ship Monk as installable app bundles for Linux, macOS and Windows, with the monk:// handler registered by the bundle and releases built by CI, instead of cargo install from a checkout."
status: in-progress
priority: P2
effort: "6d"
branch: phase-5-sync-publish
tags: [infra, desktop, release]
blockedBy: []
blocks: []
created: 2026-12-09
---

# Packaging and releases

## Overview

Ship Monk as installable app bundles for Linux, macOS and Windows, with the
`monk://` handler registered by the bundle and releases built by CI, instead
of `cargo install` from a checkout.

## Why now

- The only install path is `cargo install --path crates/monk-cli` plus a
  local build of `monk-desktop` (README, docs/app.md).
- docs/app.md "Not there yet": `monk://` registration on macOS and Windows,
  "no app bundle or installer yet". Only Linux has a handler
  (`crates/monk-desktop/packaging/linux/monk.desktop`), installed by hand.
- CI (`.github/workflows/ci.yml`) checks one Linux job; nothing builds macOS or
  Windows, so platform breakage would go unseen.

## Phases

| # | Phase | Status |
|---|-------|--------|
| 1 | [App bundles](./phase-01-app-bundles.md) | In progress (built on Linux; macOS/Windows builds wait for the CI runners) |
| 2 | [Deep-link registration on every platform](./phase-02-deep-link-registration.md) | In progress (built; manual macOS/Windows check pending) |
| 3 | [Release workflow](./phase-03-release-workflow.md) | In progress (written; first run needs a push) |

## Decision first

**ADR 0017, distribution and the `relate` dependency.** Monk needs the
`relate` binary at run time. Options: bundle a pinned `relate` inside each
app bundle (offline, one download, but Monk then ships Relate's licence and
updates); require the user to install it (today's model, with `monk doctor`
checking `relate --version`); or download it on first run (a network call
the app otherwise never makes). Check Relate's licence and redistribution
terms before choosing.

## External prerequisites (recorded, not faked)

| Need | Blocks | Unblock |
|---|---|---|
| Apple Developer ID and notarization credentials | Signed macOS bundles (unsigned ones still build) | Add the secrets to the repository |
| A Windows code-signing certificate | Signed installers (unsigned ones still build, with a SmartScreen warning) | Add the secrets |
| A macOS and a Windows machine or CI runner | Running the bundle, not only building it | GitHub-hosted runners cover the build; a manual open is still needed |

## Done means

- Each bundle installs, opens the example vault, and opens a `monk://` link
  on its platform (manual check recorded per platform).
- `cargo fmt`, `clippy -D warnings` and `cargo test` stay green on Linux, and
  the new CI matrix builds on macOS and Windows.
- docs/app.md and the README describe installing from a release; the
  "Not there yet" list drops the registration item.
- No tag is pushed and no release is published without the user's go-ahead.

## Success criteria

- [x] ADR 0017 accepted
- [ ] Bundles for Linux (.deb; no AppImage, ADR 0017), macOS (.app in a .dmg) and Windows (installer) *(configured; .deb built)*
- [ ] `monk://` links open the app from a browser on all three
- [ ] A tag builds every bundle with SHA-256 checksums attached to a draft release

## Review (2026-12-09)

An independent review of the packaging commits found, and the follow-up
commit fixed: release artifacts nested in folders (the checksum step would
fail); CRLF conversion on Windows runners (breaking `package.sh` and the tag
check; `core.autocrlf false`, `.gitattributes`); console windows for every
child process of the windowed `monk-app.exe` (`monk_core::process::no_console`);
Windows running the bundled `relate.exe` over one on `PATH` (the PATH hit is
now returned as a full path); the macOS `monk` symlink not finding the
bundled relate (`current_exe` resolved); the installer's real name
(`monk-app_<version>_x64-setup.exe`); empty Apple secrets failing the build;
and a hand-off loop for a vault reached through a symlink (`route` resolves
both paths; inbox links never go back out).

Open, low:
- A link handed to a window that is still opening a large vault (the first
  sync runs before the window polls) can pass `MAX_AGE` (30 s) and be
  dropped. Vaults reached by two bind-mounted paths get two inbox keys.
- An upgrade on Windows stops only `monk-app.exe`; a `relate serve` left
  running would keep `relate.exe` locked. Check on the first Windows
  upgrade.
