# Sourced by the packaging scripts: check the relate a package will bundle
# and stage it, with its notice, in target/release/bundled/
# (docs/adr/0017-distribution-and-the-relate-dependency.md).
#
#   stage_relate OS ARCH DEST_NAME LICENCE_PATH
#
# OS and ARCH are what `relate --version --json` must report (linux, macos
# or windows; x86_64 or aarch64). The binary is copied to
# target/release/bundled/DEST_NAME. LICENCE_PATH is where the installed
# package keeps the Apache 2.0 text, for the notice. The binary is
# $RELATE_BIN, else the relate on PATH. Sets relate_bin and relate_version.

die() { echo "package: $*" >&2; exit 1; }

stage_relate() {
  local want_os=$1 want_arch=$2 dest=$3 licence=$4
  relate_bin=${RELATE_BIN:-$(command -v relate || true)}
  [ -n "$relate_bin" ] && [ -x "$relate_bin" ] ||
    die "no relate to bundle: install it (https://relatedb.ai) or set RELATE_BIN"
  local info
  info=$("$relate_bin" --version --json | tr -d '\r') || die "$relate_bin --version --json failed"
  field() { printf '%s' "$info" | sed -n "s/.*\"$1\":\"\\([^\"]*\\)\".*/\\1/p"; }
  local os arch
  os=$(field os)
  arch=$(field arch)
  [ "$os" = darwin ] && os=macos
  [ "$arch" = arm64 ] && arch=aarch64
  [ "$os" = "$want_os" ] && [ "$arch" = "$want_arch" ] ||
    die "$relate_bin is a $os $arch build; this package needs $want_os $want_arch ($info)"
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
  cat > "$bundled/relate-NOTICE" <<NOTICE
Monk bundles the Relate graph engine, version $relate_version, beside its
own programs. Monk runs it only when no \`relate\` is on PATH, so a Relate
you install yourself takes over.

Relate is licensed under the Apache License, Version 2.0. The full text
is in $licence.

Source and releases: https://github.com/relatedb/relate
NOTICE
}
