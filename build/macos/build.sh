#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Build Monk's macOS app and disk image for this Mac (Apple silicon or
# Intel): target/packages/Monk_<version>_<arch>.dmg, Monk.app inside, with
# a bundled relate (ADR 0017). Built by cargo-packager from
# [package.metadata.packager] in crates/monk-desktop/Cargo.toml. Signing is
# left to the release workflow. Extra arguments go to the packager.
#
#   build/macos/build.sh
#   RELATE_BIN=/path/to/relate build/macos/build.sh
set -euo pipefail
cd "$(dirname "$0")/../.."
. build/lib/common.sh

[ "$(uname -s)" = Darwin ] || die "builds macOS packages only"
command -v cargo-packager >/dev/null ||
  die "cargo-packager is missing: cargo install cargo-packager --version 0.11.8 --locked"

triple=$(rustc -vV | sed -n 's/^host: //p')
# The architecture rustc builds for (under Rosetta, uname says x86_64 too).
stage_relate macos "${triple%%-*}" "relate-$triple" "Contents/Resources/relate-LICENSE.txt"

echo "build: monk and monk-app (release, $triple)"
cargo build --release --locked -p monk-cli -p monk-desktop

echo "build: packaging app,dmg (bundling relate $relate_version from $relate_bin)"
cargo packager --release -p monk-desktop --formats app,dmg "$@"

echo
for f in target/packages/*.dmg; do
  [ -f "$f" ] || continue
  echo "build: $f"
  shasum -a 256 "$f"
done
