#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Build Monk's Arch Linux / CachyOS package from this checkout: monk-app,
# monk, the desktop entry and icons, and a bundled relate when one is found
# (docs/adr/0017-distribution-and-the-relate-dependency.md). See
# docs/development.md, "Packaging".
#
#   scripts/package-arch.sh              # Arch: x86-64 baseline
#   scripts/package-arch.sh --cachyos    # CachyOS: the best of x86-64-v3/v4 this CPU runs
#   MONK_MARCH=x86-64-v3 scripts/package-arch.sh
#   RELATE_BIN=/path/to/relate scripts/package-arch.sh
#
# Writes target/arch/monk-<version>-1-x86_64.pkg.tar.zst; the package's
# description names the CPU baseline it was built for. Install it with
#   sudo pacman -U target/arch/monk-*.pkg.tar.zst

set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib/bundled-relate.sh

command -v makepkg >/dev/null || die "makepkg not found: this script is for Arch Linux and CachyOS"

march=${MONK_MARCH:-x86-64}
if [ "${1:-}" = --cachyos ]; then
  levels=$(/lib/ld-linux-x86-64.so.2 --help 2>/dev/null || true)
  if grep -q 'x86-64-v4 (supported' <<<"$levels"; then
    march=x86-64-v4
  elif grep -q 'x86-64-v3 (supported' <<<"$levels"; then
    march=x86-64-v3
  else
    die "this CPU runs neither x86-64-v3 nor v4; build the Arch package instead"
  fi
fi

# monk-app links libxdo (the tray and menus); pacman's xdotool has it.
pacman -Q xdotool >/dev/null 2>&1 ||
  die "monk-app needs libxdo to link: sudo pacman -S --needed xdotool"

relate=0
if [ -n "${RELATE_BIN:-}" ] || command -v relate >/dev/null; then
  stage_relate linux x86_64 relate /usr/share/licenses/monk/relate-LICENSE
  relate=1
  echo "package-arch: bundling relate $relate_version from $relate_bin"
else
  echo "package-arch: no relate found; the package will use one on PATH (install relate)"
fi

root=$(pwd)
out=$root/target/arch
mkdir -p "$out"
export MONK_ROOT=$root MONK_MARCH=$march MONK_RELATE=$relate
export BUILDDIR=$out/build PKGDEST=$out SRCDEST=$out/src
echo "package-arch: building for $march"
(cd crates/monk-desktop/packaging/arch && makepkg -f --noconfirm)
ls -1 "$out"/monk-*.pkg.tar.zst
