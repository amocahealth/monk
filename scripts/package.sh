#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Build Monk's package for this machine (docs/development.md, "Packaging"):
#
#   Linux (Ubuntu/Debian amd64)  target/debian/monk_<version>-1_amd64.deb   (scripts/package-deb.sh)
#   macOS (Apple silicon/Intel)  target/packages/Monk_<version>_<arch>.dmg  (Monk.app inside)
#   Windows (Git Bash)           target/packages/monk-app_<version>_x64-setup.exe
#
# Every package bundles relate (ADR 0017): $RELATE_BIN, else the relate on
# PATH. macOS and Windows packages are built by cargo-packager
# ([package.metadata.packager] in crates/monk-desktop/Cargo.toml). Signing
# is left to the release workflow. Extra arguments go to the packager.
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd -- "$root"
. scripts/lib/bundled-relate.sh

case "$(uname -s)" in
  Linux) exec scripts/package-deb.sh "$@" ;;
  Darwin) os=macos formats=app,dmg exe= licence="Contents/Resources/relate-LICENSE.txt" ;;
  MINGW* | MSYS* | CYGWIN*) os=windows formats=nsis exe=.exe licence="relate-LICENSE.txt, beside monk-app.exe" ;;
  *) die "no package for $(uname -s)" ;;
esac
command -v cargo-packager >/dev/null ||
  die "cargo-packager is missing: cargo install cargo-packager --version 0.11.8 --locked"

triple=$(rustc -vV | sed -n 's/^host: //p')
arch=${triple%%-*}
stage_relate "$os" "$arch" "relate-$triple$exe" "$licence"

echo "package: building monk and monk-app (release, $triple)"
cargo build --release --locked -p monk-cli -p monk-desktop

echo "package: packaging $formats (bundling relate $relate_version from $relate_bin)"
cargo packager --release -p monk-desktop --formats "$formats" "$@"

echo
for f in target/packages/*.dmg target/packages/*-setup.exe; do
  [ -f "$f" ] || continue
  echo "package: $f"
  sha256sum "$f" 2>/dev/null || shasum -a 256 "$f"
done
