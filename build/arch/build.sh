#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Build Monk's pacman package from this checkout, for CachyOS and Arch Linux
# on x86_64 (AMD, Intel) and Arch Linux ARM on aarch64 (Snapdragon): monk-app,
# monk, the desktop entry and icons, and a bundled relate when one is found
# (docs/adr/0017-distribution-and-the-relate-dependency.md). See
# build/arch/README.md.
#
#   build/arch/build.sh                  # the distributable baseline: x86-64, or generic on aarch64
#   build/arch/build.sh --cachyos        # CachyOS: the best of x86-64-v3/v4 this CPU runs
#   build/arch/build.sh --cpu znver5     # tuned for one CPU (see build/lib/common.sh for the names)
#   RELATE_BIN=/path/to/relate build/arch/build.sh
#
# Writes target/arch/monk-<version>-1-<arch>.pkg.tar.zst; the package's
# description names the CPU it was built for. Install it with
#   sudo pacman -U target/arch/monk-*.pkg.tar.zst

set -euo pipefail
cd "$(dirname "$0")/../.."
. build/lib/common.sh

usage() { sed -n '4,/^$/s/^# \{0,1\}//p' "$0"; }

arch=$(host_arch)
cpu=$(default_cpu "$arch")
while [ $# -gt 0 ]; do
  case "$1" in
    --cachyos)
      [ "$arch" = x86_64 ] || die "--cachyos is for x86_64; on aarch64 use --cpu oryon-1 or native"
      cpu=$(best_x86_level)
      ;;
    --cpu)
      [ $# -ge 2 ] || die "--cpu needs a name"
      cpu=$2
      shift
      ;;
    --cpu=*) cpu=${1#--cpu=} ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
  esac
  shift
done
check_cpu "$arch" "$cpu"

command -v makepkg >/dev/null || die "makepkg not found: this script is for Arch Linux, CachyOS and Arch Linux ARM"
missing=()
for pkg in xdotool webkit2gtk-4.1 gtk3 openssl; do
  pacman -Q "$pkg" >/dev/null 2>&1 || missing+=("$pkg")
done
[ ${#missing[@]} -eq 0 ] ||
  die "missing ${missing[*]} (monk-app links them): run build/arch/deps.sh, or sudo pacman -S --needed ${missing[*]}"
command -v cargo >/dev/null || die "cargo not found: run build/arch/deps.sh"

relate=0
if [ -n "${RELATE_BIN:-}" ] || command -v relate >/dev/null; then
  stage_relate linux "$arch" relate /usr/share/licenses/monk/relate-LICENSE
  relate=1
  echo "build: bundling relate $relate_version from $relate_bin"
else
  echo "build: no relate found; the package will use one on PATH (install relate)"
fi

root=$(pwd)
out=$root/target/arch
mkdir -p "$out"
export MONK_ROOT=$root MONK_CPU=$cpu MONK_RELATE=$relate
export BUILDDIR=$out/build PKGDEST=$out SRCDEST=$out/src
echo "build: monk for $arch, target-cpu $cpu"
(cd build/arch && makepkg -f --noconfirm)
for f in "$out"/monk-*.pkg.tar.zst; do
  [ -f "$f" ] && sha256sum "$f"
done
echo "Install: sudo pacman -U target/arch/monk-*-$arch.pkg.tar.zst"
