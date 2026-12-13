#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Install what build/ubuntu/build.sh needs on Ubuntu 22.04+ or Debian 12+,
# amd64 or arm64: the build tools and the app's libraries (apt), rustup with
# the toolchain in rust-toolchain.toml, cargo-deb and relate. Asks for sudo
# once, for apt. Safe to rerun: it skips what is there.
set -euo pipefail
cd "$(dirname "$0")/../.."
. build/lib/common.sh

command -v apt-get >/dev/null || die "apt-get not found: this script is for Ubuntu and Debian"

packages=(
  build-essential curl git pkg-config file dpkg-dev
  libssl-dev libgtk-3-dev libwebkit2gtk-4.1-dev libxdo-dev
)
echo "deps: sudo apt-get install ${packages[*]}"
sudo apt-get update
sudo apt-get install -y --no-install-recommends "${packages[@]}"

if ! command -v rustup >/dev/null; then
  echo "deps: installing rustup (https://rustup.rs)"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi
# The toolchain named in rust-toolchain.toml, with its components.
rustup show active-toolchain >/dev/null 2>&1 || rustup toolchain install
rustup show active-toolchain

# The version the release workflow uses.
command -v cargo-deb >/dev/null || cargo install cargo-deb --version 3.8.0 --locked

if ! command -v relate >/dev/null; then
  echo "deps: installing relate (the installer checks its signature and SHA-256)"
  curl -sSfL https://relatedb.ai/install.sh | bash
  echo "deps: relate is in ~/.local/bin; make sure that is on PATH"
fi
echo "deps: done. Next: build/ubuntu/build.sh --help"
