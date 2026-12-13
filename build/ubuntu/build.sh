#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Build Monk's .deb for Ubuntu and Debian on amd64 (AMD, Intel) or arm64
# (Snapdragon and other ARM64): monk-app, monk, a bundled relate
# (docs/adr/0017-distribution-and-the-relate-dependency.md), the desktop
# entry and icons. The package is for the architecture of the machine that
# builds it. See build/ubuntu/README.md.
#
#   build/ubuntu/build.sh                  # the distributable baseline; bundles the relate on PATH
#   build/ubuntu/build.sh --cpu znver4     # tuned for one CPU (see build/lib/common.sh for the names)
#   RELATE_BIN=/path/to/relate build/ubuntu/build.sh
#
# Writes target/debian/monk_<version>-1_<arch>.deb, or
# monk_<version>-1_<arch>-<cpu>.deb for a tuned build. Options after `--`
# go to `cargo deb` (for example -- --deb-revision 2).
set -euo pipefail
cd "$(dirname "$0")/../.."
. build/lib/common.sh

usage() { sed -n '4,/^$/s/^# \{0,1\}//p' "$0"; }

[ "$(uname -s)" = Linux ] || die "builds Linux packages only"
deb_arch=$(dpkg --print-architecture 2>/dev/null) || die "dpkg is missing: build on Ubuntu or Debian"
case "$deb_arch" in
  amd64) arch=x86_64 ;;
  arm64) arch=aarch64 ;;
  *) die "builds amd64 and arm64 packages; this machine is $deb_arch" ;;
esac

cpu=$(default_cpu "$arch")
deb_args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --cpu)
      [ $# -ge 2 ] || die "--cpu needs a name"
      cpu=$2
      shift
      ;;
    --cpu=*) cpu=${1#--cpu=} ;;
    -h | --help) usage; exit 0 ;;
    --) shift; deb_args=("$@"); break ;;
    *) die "unknown option $1 (see --help)" ;;
  esac
  shift
done
check_cpu "$arch" "$cpu"

command -v cargo >/dev/null || die "cargo not found: run build/ubuntu/deps.sh"
command -v cargo-deb >/dev/null || die "cargo-deb is missing: run build/ubuntu/deps.sh, or cargo install cargo-deb --locked"
command -v dpkg-shlibdeps >/dev/null || die "dpkg-shlibdeps is missing: sudo apt install dpkg-dev"
for lib in webkit2gtk-4.1 gtk+-3.0 openssl; do
  pkg-config --exists "$lib" 2>/dev/null || die "the $lib development files are missing: run build/ubuntu/deps.sh"
done

stage_relate linux "$arch" relate /usr/share/common-licenses/Apache-2.0

# A tuned build rebuilds target/release with its own flags; the next
# baseline build rebuilds it again, so a baseline package never carries
# tuned binaries.
if [ "$cpu" = "$(default_cpu "$arch")" ]; then
  unset RUSTFLAGS
else
  export RUSTFLAGS="-C target-cpu=$cpu"
fi

echo "build: monk and monk-app (release, $deb_arch, target-cpu $cpu)"
cargo build --release --locked -p monk-cli -p monk-desktop

echo "build: packaging (bundling relate $relate_version from $relate_bin)"
cargo deb -p monk-desktop --no-build ${deb_args[@]+"${deb_args[@]}"}

deb=$(ls -t target/debian/monk_*_"$deb_arch".deb | head -n 1)
if [ "$cpu" != "$(default_cpu "$arch")" ]; then
  tuned=${deb%.deb}-$cpu.deb
  mv -f "$deb" "$tuned"
  deb=$tuned
fi
echo
echo "build: $deb"
sha256sum "$deb"
echo "Install: sudo apt install ./$deb"
