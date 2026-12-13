#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Build Monk's package for the machine this runs on, by running the script
# for its system (build/README.md). Arguments go to that script.
#
#   CachyOS, Arch Linux, Arch Linux ARM  build/arch/build.sh      target/arch/monk-<version>-1-<arch>.pkg.tar.zst
#   Ubuntu, Debian (amd64, arm64)        build/ubuntu/build.sh    target/debian/monk_<version>-1_<arch>.deb
#   macOS (Apple silicon, Intel)         build/macos/build.sh     target/packages/Monk_<version>_<arch>.dmg
#   Windows (x64, ARM64), from Git Bash  build/windows/build.ps1  target/packages/monk-app_<version>_<arch>-setup.exe
set -euo pipefail
cd "$(dirname "$0")/.."
. build/lib/common.sh

case "$(uname -s)" in
  Linux)
    [ -r /etc/os-release ] || die "cannot tell which Linux this is (no /etc/os-release)"
    # shellcheck disable=SC1091
    ids=" $(. /etc/os-release && echo "${ID:-} ${ID_LIKE:-}") "
    case "$ids" in
      *" arch "* | *" cachyos "* | *" archarm "*) exec build/arch/build.sh "$@" ;;
      *" ubuntu "* | *" debian "*) exec build/ubuntu/build.sh "$@" ;;
      *) die "no package script for this Linux (${ids# }); see build/README.md" ;;
    esac
    ;;
  Darwin) exec build/macos/build.sh "$@" ;;
  MINGW* | MSYS* | CYGWIN*)
    ps=$(command -v pwsh || command -v powershell || true)
    [ -n "$ps" ] || die "PowerShell not found; run build/windows/build.ps1 from PowerShell"
    exec "$ps" -NoProfile -ExecutionPolicy Bypass -File build/windows/build.ps1 "$@"
    ;;
  *) die "no package for $(uname -s)" ;;
esac
