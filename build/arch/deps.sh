#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Install what build/arch/build.sh needs on CachyOS, Arch Linux or Arch
# Linux ARM: the build tools, the app's libraries, rustup (the repository
# pins its toolchain in rust-toolchain.toml) and relate. Asks for sudo once,
# for pacman. Safe to rerun: it skips what is there.
set -euo pipefail
cd "$(dirname "$0")/../.."
. build/lib/common.sh

command -v pacman >/dev/null || die "pacman not found: this script is for Arch Linux, CachyOS and Arch Linux ARM"

packages=(base-devel git curl pkgconf openssl gtk3 webkit2gtk-4.1 xdotool libayatana-appindicator)
if ! command -v rustup >/dev/null; then
  if pacman -Q rust >/dev/null 2>&1; then
    # pacman's rust ignores rust-toolchain.toml and is older than the
    # workspace's rust-version; rustup replaces it.
    die "pacman's rust package is installed; replace it with rustup: sudo pacman -S rustup (it removes rust), then rerun"
  fi
  packages+=(rustup)
fi
echo "deps: sudo pacman -S --needed ${packages[*]}"
sudo pacman -S --needed --noconfirm "${packages[@]}"

# The toolchain named in rust-toolchain.toml, with its components.
rustup show active-toolchain >/dev/null 2>&1 || rustup toolchain install
rustup show active-toolchain

if ! command -v relate >/dev/null; then
  echo "deps: installing relate (the installer checks its signature and SHA-256)"
  curl -sSfL https://relatedb.ai/install.sh | bash
  echo "deps: relate is in ~/.local/bin; make sure that is on PATH"
fi
echo "deps: done. Next: build/arch/build.sh --help"
