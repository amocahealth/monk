#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Build Monk's .deb for Ubuntu and Debian on amd64: monk-app, monk, a
# bundled relate (docs/adr/0017-distribution-and-the-relate-dependency.md),
# the desktop entry and icons. See docs/development.md, "Packaging".
#
#   scripts/package-deb.sh                 # bundles the relate on PATH
#   RELATE_BIN=/path/to/relate scripts/package-deb.sh
#
# Extra arguments go to `cargo deb` (for example --deb-revision 2).
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd -- "$root"
. scripts/lib/bundled-relate.sh

[ "$(uname -s)" = Linux ] || die "builds Linux packages only"
arch=$(dpkg --print-architecture 2>/dev/null) || die "dpkg is missing: build on Ubuntu or Debian"
[ "$arch" = amd64 ] || die "builds amd64 packages; this machine is $arch"
command -v cargo-deb >/dev/null || die "cargo-deb is missing: cargo install cargo-deb --locked"
command -v dpkg-shlibdeps >/dev/null || die "dpkg-shlibdeps is missing: sudo apt install dpkg-dev"

stage_relate linux x86_64 relate /usr/share/common-licenses/Apache-2.0

echo "package-deb: building monk and monk-app (release)"
cargo build --release --locked -p monk-cli -p monk-desktop

echo "package-deb: packaging (bundling relate $relate_version from $relate_bin)"
cargo deb -p monk-desktop --no-build "$@"

deb=$(ls -t target/debian/monk_*_amd64.deb | head -n 1)
echo
echo "package-deb: $deb"
sha256sum "$deb"
echo "Install: sudo apt install ./$deb"
