# 0017. Monk ships as packages that bundle `relate`

- Status: Accepted
- Date: 2026-12-09

## Context

Until now Monk installed only from a checkout: `cargo install --path
crates/monk-cli`, a local build of `monk-desktop`, and Relate installed
separately with its own script. The desktop app needs to install like any
other app on Ubuntu, with an icon in the app grid and the `monk://` handler
registered.

Monk needs the `relate` binary at run time for the harness graph (ADR 0002).
Three ways to provide it:

1. **Bundle a copy** in the package. One download works offline on a fresh
   machine. Monk then ships a fixed Relate version until the package is
   rebuilt.
2. **Require a separate install**, as before. Smaller package, Relate updates
   itself, but setup takes two steps, and the app's graph features stay off
   until the second.
3. **Download on first run.** The app would make a network call it otherwise
   never makes, and install a binary nobody reviewed.

Relate v1.5.0 reports its binary licence as Apache 2.0
(`relate --version --json`), which allows redistribution with the licence
text and a notice. Its source and releases are public
(<https://github.com/relatedb/relate>).

## Decision

- The first package is a `.deb` for Ubuntu (and Debian) on amd64, built with
  `cargo-deb` from metadata in `crates/monk-desktop/Cargo.toml` by
  `scripts/package-deb.sh`. macOS, Windows and other formats follow in the
  packaging plan.
- The package **bundles a copy of `relate`** in `/usr/lib/monk/relate`, with
  a notice in `/usr/share/doc/monk/relate-NOTICE` pointing to the Apache 2.0
  text in `/usr/share/common-licenses/`. The build bundles the `relate` on
  the builder's `PATH` (or `RELATE_BIN`), and refuses a binary that is not a
  Linux x86_64 build or does not report an Apache licence.
- macOS and Windows get a `Monk.app` in a `.dmg` and an NSIS installer,
  built with `cargo-packager` (0.11) from `[package.metadata.packager]` in
  the same `Cargo.toml` by `scripts/package.sh`. `cargo-deb` stays for the
  `.deb`, which needs `dpkg-shlibdeps` and the dpkg triggers that
  cargo-packager's `.deb` lacks. Both bundles carry `monk-app`, `monk` and
  `relate` in one folder (`Contents/MacOS/`, the install folder), with
  Relate's notice and the Apache 2.0 text as `relate-NOTICE` and
  `relate-LICENSE.txt`. The Windows installer installs for the current user
  (no administrator prompt).
- `monk_graph::program` decides which `relate` runs. A `relate` on `PATH`
  always wins. A bare `[graph] relate_bin` (the default, `relate`) that is not
  on `PATH` falls back to `<bin dir>/../lib/monk/relate` (the `.deb`), then
  to `<bin dir>/relate` (the app bundle and the installer), with `.exe` on
  Windows. A `relate` found on `PATH` is run by its full path, since Windows
  searches the program's own folder (where the bundled copy is) first. A
  path the user sets is used as written. `monk doctor` names the program it
  runs.
- The package declares its library dependencies with `dpkg-shlibdeps`
  (`depends = "$auto"`) and recommends `libayatana-appindicator3-1` for the
  tray icon, which the app loads at run time and can do without.

## Consequences

- A fresh Ubuntu machine gets a working Monk, graph included, from one
  `apt install ./monk_*.deb`.
- The bundled Relate ages with the package. Users who install Relate
  themselves get theirs, since `PATH` wins. A store written by a newer Relate
  may not open with an older bundled one; rebuild the package when Relate's
  store format changes.
- Every release must recheck Relate's licence; the build script stops if it
  changes.
- The package is about 40 MB larger because of the bundled `relate`.
- No AppImage. A WebKitGTK app in an AppImage needs WebKit's helper
  programs moved into the image and the library patched to find them;
  cargo-packager does neither, so its AppImage would run only where the host
  has the same WebKitGTK, which is no better than the `.deb`. Other Linux
  distributions build from source until a format that works is chosen.
- `relate` is only as portable as Monk around it: the `.deb` depends on the
  glibc and libraries of the Ubuntu release it was built on, so releases
  build on the oldest Ubuntu they support.
