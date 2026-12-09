# 0017. Monk ships as an Ubuntu package that bundles `relate`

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
- `monk_graph::program` decides which `relate` runs. A `relate` on `PATH`
  always wins. A bare `[graph] relate_bin` (the default, `relate`) that is not
  on `PATH` falls back to `<bin dir>/../lib/monk/relate`, next to Monk's own
  binaries. A path the user sets is used as written. `monk doctor` names the
  program when it is the bundled copy.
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
