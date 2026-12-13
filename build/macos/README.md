# macOS

This builds `Monk.app` and a `.dmg` for the Mac it runs on, Apple silicon
or Intel. The build uses cargo-packager, reading
`[package.metadata.packager]` in `crates/monk-desktop/Cargo.toml`. A copy
of Relate is bundled in `Monk.app/Contents/MacOS/`.

## 1. Prerequisites

You need:
- the Xcode command line tools (`xcode-select --install`);
- rustup, which reads the toolchain from `rust-toolchain.toml`;
- `cargo-packager` (`cargo install cargo-packager --version 0.11.8 --locked`);
- Relate, for this Mac (`curl -sSfL https://relatedb.ai/install.sh | bash`).

## 2. Build

```bash
build/macos/build.sh
RELATE_BIN=/path/to/relate build/macos/build.sh
```

The `.dmg` is written to `target/packages/Monk_<version>_<arch>.dmg`. Open
it and drag Monk to Applications. Packages built here are not signed, so
macOS asks you to confirm the first open: Control-click the app, then
choose **Open**. The release workflow signs and notarizes when its secrets
are set ([development.md](../../docs/development.md#cutting-a-release)).

To use `monk` in a terminal:

```bash
sudo ln -s /Applications/Monk.app/Contents/MacOS/monk /usr/local/bin/monk
```
