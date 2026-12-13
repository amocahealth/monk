# 0037. ARM64 packages; Windows ARM64 bundles the x64 Relate

- Status: Accepted
- Date: 2026-12-13

## Context

[ADR 0017](0017-distribution-and-the-relate-dependency.md) made Monk ship
as packages that bundle `relate`, and the scripts that build them assumed
x86_64. The Ubuntu script refused anything but amd64, the PKGBUILD named
only `x86_64`, and the Windows installer was x64 only. Researchers
increasingly use ARM64 laptops, in particular Snapdragon X machines
running Windows 11 or Linux, and Monk itself has no x86-only code.

Relate 1.6.0 publishes Linux builds for x86_64 and aarch64, macOS builds
for both, and a Windows build for x64 only. There is no Windows ARM64
Relate.

The packaging scripts had also grown across `scripts/` and
`crates/monk-desktop/packaging/`, with one OS-sniffing entry point. Adding
architectures there would have doubled the branches in each script.

## Decision

- Monk ships packages for **x86_64 and aarch64** where its dependencies
  allow:
  - `.deb` for amd64 and arm64;
  - pacman packages for x86_64 (CachyOS, Arch) and aarch64 (Arch Linux ARM);
  - Windows installers for x64 and ARM64;
  - macOS for Apple silicon and Intel.

  Each package is built natively on its own architecture, in CI on
  GitHub's `ubuntu-22.04-arm` and `windows-11-arm` runners.
- **Windows ARM64 bundles the x64 `relate.exe`**, which Windows 11 runs
  under its x64 emulation, until Relate publishes an ARM64 build. The
  build accepts that one mismatch and nothing else. The bundled
  `relate-NOTICE` says the copy is emulated. Monk's own binaries are
  native. Monk already finds `relate.exe` beside `monk-app.exe` with no
  architecture check (`monk-graph/src/program.rs`), so nothing at run time
  changes.
- The packaging scripts live in **`build/`**, one folder per system
  (`arch/`, `ubuntu/`, `windows/`, `macos/`). Each folder has a `deps`
  script and a `build` script, and the shell scripts share
  `build/lib/common.sh`. Windows uses native PowerShell, so a Windows
  build no longer needs Git Bash.
- **CPU tuning is opt-in.** A package targets its architecture's
  baseline (`x86-64`, or aarch64 `generic`). `--cpu` builds for one family
  instead (`x86-64-v3`/`v4`, `znver4`/`znver5`, `oryon-1`, `native`), and
  such a package names its CPU. Release packages always use the baseline.

## Consequences

- Snapdragon and other ARM64 machines get native Monk packages. On
  Windows ARM64, Relate's work (indexing, queries) runs emulated and is
  slower than on x64. When Relate ships `relate-windows-arm64.exe`, change
  the release matrix's `relate` for `windows-11-arm`. The build then takes
  the native binary with no other change.
- The release takes two more CI jobs. ARM64 builds cannot be checked on an
  x86_64 workstation, so CI is the first place they are proven.
- On aarch64 Windows, `ring` (the TLS library under `reqwest`) needs
  clang. `deps.ps1` and the CI jobs install LLVM.
- `scripts/` is gone. Anything that called `scripts/package*.sh` calls
  `build/package.sh` or a system's `build/<system>/build.sh` instead.
