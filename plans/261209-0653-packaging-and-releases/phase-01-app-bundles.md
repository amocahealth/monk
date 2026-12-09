---
phase: 1
title: "App bundles"
status: in-progress
priority: P2
effort: "3d"
dependencies: []
---

# Phase 1: App bundles

## Goal

`monk-app` and `monk` build into an installable bundle per platform, each
with the app icon, the version from `[workspace.package]` (`0.1.0`), and
`relate` handled as ADR 0017 decides.

## Current state (audit 2026-12-09)

- `monk-desktop` builds the `monk-app` binary with Dioxus 0.7 (`dioxus` with
  the `desktop` feature). There is no `Dioxus.toml` and no bundle config.
- `monk app` finds `monk-app` next to `monk` or on `PATH`.
- The tray icon is drawn in code (`ui/system.rs`, `icon_rgba`); there is no
  icon file to reuse for bundles.

## Steps

1. Write ADR 0017 (see plan.md) and get it accepted.
2. Pick the bundler. Check the current `dx bundle` (dioxus-cli 0.7) options
   for .app/.dmg, .msi/NSIS, .deb/AppImage, URL schemes and extra binaries;
   compare `cargo-packager`. Prefer the one that can put both `monk-app` and
   `monk` (and `relate`, if bundled) in one package.
3. Add an icon set (SVG source plus the PNG/ICNS/ICO sizes each platform
   needs) under `crates/monk-desktop/packaging/icons/`, ASCII file names.
4. Bundle config: identifier (reverse-DNS), product name, version, icons,
   Linux dependencies (WebKitGTK 4.1, GTK 3; AppIndicator optional for the
   tray).
5. Put `monk` on `PATH` where the platform allows (a .deb does; for .app and
   Windows, document how `monk app` and the CLI find each other).
6. A `scripts/bundle.sh` (or `just`/`cargo xtask`, whichever the repo
   prefers) that builds the bundle for the host platform.

## Tests

- The Linux bundle builds in CI and its AppImage starts with `--version`
  (headless).
- A manual install-and-open on each platform, recorded in this plan's
  `reports/`.

## Todo

- [x] ADR 0017 (bundle `relate`; `monk_graph::program` falls back to `../lib/monk/relate`)
- [x] Bundler chosen for Linux: `cargo-deb` (metadata in `crates/monk-desktop/Cargo.toml`); macOS/Windows still open
- [x] Icon set (`packaging/icons/`: SVG source, PNGs from `render.py`; window and tray use the 64 px PNG)
- [ ] Bundle config for three platforms *(Ubuntu/Debian amd64 `.deb` done)*
- [x] Host-platform bundle script: `scripts/package-deb.sh` (Ubuntu/Debian amd64)
