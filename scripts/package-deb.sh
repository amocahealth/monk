#!/usr/bin/env bash
# Build Monk's .deb for Ubuntu and Debian on amd64: monk-app, monk, a
# bundled relate (docs/adr/0017-distribution-and-the-relate-dependency.md),
# the desktop entry and icons. See docs/development.md, "Packaging".
#
#   scripts/package-deb.sh                 # bundles the relate on PATH
#   RELATE_BIN=/path/to/relate scripts/package-deb.sh
#
# Extra arguments go to `cargo deb` (for example --deb-revision 2).
set -euo pipefail

die() { echo "package-deb: $*" >&2; exit 1; }

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd -- "$root"

[ "$(uname -s)" = Linux ] || die "builds Linux packages only"
arch=$(dpkg --print-architecture 2>/dev/null) || die "dpkg is missing: build on Ubuntu or Debian"
[ "$arch" = amd64 ] || die "builds amd64 packages; this machine is $arch"
command -v cargo-deb >/dev/null || die "cargo-deb is missing: cargo install cargo-deb --locked"
command -v dpkg-shlibdeps >/dev/null || die "dpkg-shlibdeps is missing: sudo apt install dpkg-dev"

relate=${RELATE_BIN:-$(command -v relate || true)}
[ -n "$relate" ] && [ -x "$relate" ] ||
  die "no relate to bundle: install it (https://relatedb.ai) or set RELATE_BIN"
info=$("$relate" --version --json) || die "$relate --version --json failed"
field() { printf '%s' "$info" | sed -n "s/.*\"$1\":\"\\([^\"]*\\)\".*/\\1/p"; }
[ "$(field os)" = linux ] && [ "$(field arch)" = x86_64 ] ||
  die "$relate is not a Linux x86_64 build ($info)"
case "$(field license)" in
  Apache*) ;;
  *) die "relate reports licence '$(field license)'; ADR 0017 covers Apache 2.0 only" ;;
esac
relate_version=$(field version)
[ -n "$relate_version" ] || die "cannot read relate's version from: $info"

echo "package-deb: building monk and monk-app (release)"
cargo build --release --locked -p monk-cli -p monk-desktop

bundled=target/release/bundled
mkdir -p "$bundled"
install -m 755 "$relate" "$bundled/relate"
cat > "$bundled/relate-NOTICE" <<NOTICE
Monk bundles the Relate graph engine, version $relate_version, as
/usr/lib/monk/relate. Monk runs it only when no \`relate\` is on PATH, so
a Relate you install yourself takes over.

Relate is licensed under the Apache License, Version 2.0. The full text
is in /usr/share/common-licenses/Apache-2.0.

Source and releases: https://github.com/relatedb/relate
NOTICE

echo "package-deb: packaging (bundling relate $relate_version from $relate)"
cargo deb -p monk-desktop --no-build "$@"

deb=$(ls -t target/debian/monk_*_amd64.deb | head -n 1)
echo
echo "package-deb: $deb"
sha256sum "$deb"
echo "Install: sudo apt install ./$deb"
