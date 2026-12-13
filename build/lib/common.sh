# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Sourced by the build scripts in build/*/build.sh (build/README.md). It
# expects to run from the repository root and gives them:
#
#   die MESSAGE...           print to stderr and exit 1
#   host_arch                x86_64 or aarch64, from `uname -m`
#   default_cpu ARCH         the distributable baseline: x86-64 or generic
#   check_cpu ARCH CPU       refuse a CPU name that is not for ARCH
#   best_x86_level           x86-64-v4 or x86-64-v3, the best this CPU runs
#   stage_relate OS ARCH DEST_NAME LICENCE_PATH [EMULATED_ARCH]
#
# CPU names are rustc's `-C target-cpu` values
# (`rustc --print target-cpus --target <triple>` lists them):
#
#   x86_64 (AMD, Intel)  x86-64 (default), x86-64-v3, x86-64-v4,
#                        znver4 (Ryzen 7000, EPYC 9004), znver5 (Ryzen 9000), native
#   aarch64 (Snapdragon) generic (default), oryon-1 (Snapdragon X Elite / X Plus), native

die() {
  echo "build: $*" >&2
  exit 1
}

host_arch() {
  case "$(uname -m)" in
    x86_64 | amd64) echo x86_64 ;;
    aarch64 | arm64) echo aarch64 ;;
    *) die "unsupported CPU architecture $(uname -m): Monk builds for x86_64 and aarch64" ;;
  esac
}

default_cpu() {
  case "$1" in
    x86_64) echo x86-64 ;;
    aarch64) echo generic ;;
    *) die "unknown architecture $1" ;;
  esac
}

check_cpu() {
  local arch=$1 cpu=$2
  case "$arch:$cpu" in
    x86_64:x86-64 | x86_64:x86-64-v3 | x86_64:x86-64-v4 | x86_64:znver4 | x86_64:znver5 | x86_64:native) ;;
    aarch64:generic | aarch64:oryon-1 | aarch64:native) ;;
    x86_64:*) die "--cpu $cpu: use x86-64, x86-64-v3, x86-64-v4, znver4, znver5 or native on x86_64" ;;
    aarch64:*) die "--cpu $cpu: use generic, oryon-1 or native on aarch64" ;;
    *) die "unknown architecture $arch" ;;
  esac
}

# The x86-64 microarchitecture levels this CPU runs, as glibc's loader
# reports them (CachyOS picks its repositories the same way).
best_x86_level() {
  local levels
  levels=$(/lib/ld-linux-x86-64.so.2 --help 2>/dev/null || true)
  if grep -q 'x86-64-v4 (supported' <<<"$levels"; then
    echo x86-64-v4
  elif grep -q 'x86-64-v3 (supported' <<<"$levels"; then
    echo x86-64-v3
  else
    die "this CPU runs neither x86-64-v3 nor v4; build without --cachyos"
  fi
}

# Check the relate a package will bundle and stage it, with its notice, in
# target/release/bundled/ (docs/adr/0017-distribution-and-the-relate-dependency.md).
#
# OS and ARCH are what `relate --version --json` must report (linux, macos
# or windows; x86_64 or aarch64). EMULATED_ARCH, when given, is also
# accepted and noted as emulated: Relate publishes no Windows arm64 build,
# so Windows on ARM bundles the x64 one, which runs under emulation
# (docs/adr/0037-arm64-packages.md). The binary is copied to
# target/release/bundled/DEST_NAME. LICENCE_PATH is where the installed
# package keeps the Apache 2.0 text, for the notice. The binary is
# $RELATE_BIN, else the relate on PATH. Sets relate_bin and relate_version.
stage_relate() {
  local want_os=$1 want_arch=$2 dest=$3 licence=$4 emulated_arch=${5:-}
  relate_bin=${RELATE_BIN:-$(command -v relate || true)}
  [ -n "$relate_bin" ] && [ -x "$relate_bin" ] ||
    die "no relate to bundle: install it (https://relatedb.ai) or set RELATE_BIN"
  local info
  info=$("$relate_bin" --version --json | tr -d '\r') || die "$relate_bin --version --json failed"
  field() { printf '%s' "$info" | sed -n "s/.*\"$1\":\"\\([^\"]*\\)\".*/\\1/p"; }
  local os arch emulated=
  os=$(field os)
  arch=$(field arch)
  [ "$os" = darwin ] && os=macos
  [ "$arch" = arm64 ] && arch=aarch64
  [ "$arch" = amd64 ] && arch=x86_64
  if [ "$os" = "$want_os" ] && [ -n "$emulated_arch" ] && [ "$arch" = "$emulated_arch" ]; then
    emulated=1
  elif [ "$os" != "$want_os" ] || [ "$arch" != "$want_arch" ]; then
    die "$relate_bin is a $os $arch build; this package needs $want_os $want_arch ($info)"
  fi
  case "$(field license)" in
    Apache*) ;;
    *) die "relate reports licence '$(field license)'; ADR 0017 covers Apache 2.0 only" ;;
  esac
  relate_version=$(field version)
  [ -n "$relate_version" ] || die "cannot read relate's version from: $info"

  local bundled=target/release/bundled
  mkdir -p "$bundled"
  cp "$relate_bin" "$bundled/$dest"
  chmod 755 "$bundled/$dest"
  local note=""
  [ -n "$emulated" ] && note="
This copy is the $arch build of Relate: there is no $want_arch build, so
it runs under the system's emulation."
  cat >"$bundled/relate-NOTICE" <<NOTICE
Monk bundles the Relate graph engine, version $relate_version, beside its
own programs. Monk runs it only when no \`relate\` is on PATH, so a Relate
you install yourself takes over.$note

Relate is licensed under the Apache License, Version 2.0. The full text
is in $licence.

Source and releases: https://github.com/relatedb/relate
NOTICE
}
