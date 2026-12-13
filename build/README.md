# Building Monk's packages

This folder builds an installable Monk for each supported system: the
desktop app (`monk-app`), the `monk` command, and a bundled copy of
[Relate](https://relatedb.ai), all in one package
([ADR 0017](../docs/adr/0017-distribution-and-the-relate-dependency.md)).
Each package is built on the system and CPU architecture it is for.

`build/package.sh` picks the right script for the machine it runs on. You
can also run a system's script directly.

| System | CPU | Script | Package |
|---|---|---|---|
| CachyOS, Arch Linux | x86_64: AMD, Intel | [`arch/`](arch/README.md) | `target/arch/monk-<version>-1-x86_64.pkg.tar.zst` |
| Arch Linux ARM | aarch64: Snapdragon | [`arch/`](arch/README.md) | `target/arch/monk-<version>-1-aarch64.pkg.tar.zst` |
| Ubuntu 22.04+, Debian 12+ | amd64: AMD, Intel | [`ubuntu/`](ubuntu/README.md) | `target/debian/monk_<version>-1_amd64.deb` |
| Ubuntu 22.04+, Debian 12+ | arm64: Snapdragon | [`ubuntu/`](ubuntu/README.md) | `target/debian/monk_<version>-1_arm64.deb` |
| Windows 10/11 | x64: AMD, Intel | [`windows/`](windows/README.md) | `target\packages\monk-app_<version>_x64-setup.exe` |
| Windows 11 on ARM | ARM64: Snapdragon | [`windows/`](windows/README.md) | `target\packages\monk-app_<version>_arm64-setup.exe` |
| macOS 11+ | Apple silicon, Intel | [`macos/`](macos/README.md) | `target/packages/Monk_<version>_<arch>.dmg` |

## The steps

Each system's folder has two scripts:

1. `deps` installs the build tools, the app's libraries, Rust (rustup, with
   the toolchain pinned in `rust-toolchain.toml`), the packager and Relate.
   Run it once. It asks before installing system packages and skips what is
   already there.
2. `build` checks those, then builds a release and packages it.

```bash
build/arch/deps.sh   && build/arch/build.sh       # CachyOS, Arch, Arch Linux ARM
build/ubuntu/deps.sh && build/ubuntu/build.sh     # Ubuntu, Debian
```

```powershell
pwsh -File build\windows\deps.ps1                 # Windows, x64 or ARM64
pwsh -File build\windows\build.ps1
```

## CPU tuning

By default a package runs on every CPU of its architecture. `--cpu`
(`-Cpu` on Windows) builds for one CPU family instead. The result is
faster on that family, and **does not start on older CPUs**. Use it for
your own machine, not for a package you hand out.

| Architecture | `--cpu` | For |
|---|---|---|
| x86_64 | `x86-64` (default) | Any 64-bit AMD or Intel CPU |
| x86_64 | `x86-64-v3` | AVX2: Ryzen (Zen 1 and later), Intel Haswell and later. CachyOS's v3 repositories |
| x86_64 | `x86-64-v4` | AVX-512: Ryzen 7000/9000 (Zen 4, Zen 5), some Intel. CachyOS's v4 repositories |
| x86_64 | `znver4` | AMD Zen 4: Ryzen 7000/8000, EPYC 9004 |
| x86_64 | `znver5` | AMD Zen 5: Ryzen 9000, Ryzen AI 300, EPYC 9005 |
| aarch64 | `generic` (default) | Any 64-bit ARM CPU |
| aarch64 | `oryon-1` | Qualcomm Snapdragon X Elite and X Plus |
| either | `native` | Exactly the CPU that builds it |

On CachyOS, `build/arch/build.sh --cachyos` picks `x86-64-v3` or
`x86-64-v4`, whichever this CPU runs, the way CachyOS picks its
repositories.

## Relate on each platform

The package bundles the `relate` it finds: `$RELATE_BIN`, else the one on
`PATH`. The build checks that it is the right system and architecture,
and that it reports the Apache 2.0 licence. Monk uses the bundled copy
only when no `relate` is on `PATH`; `monk doctor` says which one runs.

Relate publishes builds for Linux x86_64 and aarch64, macOS, and Windows
x64. There is **no Windows ARM64 build**, so the Windows ARM64 installer
bundles the x64 `relate.exe`, which Windows 11 runs under its x64
emulation ([ADR 0037](../docs/adr/0037-arm64-packages.md)). Monk itself
runs natively.

## Shared code

`lib/common.sh` holds what the shell scripts share: architecture and CPU
names, and `stage_relate`. That function checks the Relate binary and
copies it, with its licence notice, to `target/release/bundled/`.
`windows/build.ps1` does the same checks in PowerShell.

The package metadata (files, icons, desktop entry, deep links) lives with
the app, in `crates/monk-desktop/Cargo.toml` (`[package.metadata.deb]`,
`[package.metadata.packager]`) and `crates/monk-desktop/packaging/`. The
app icon is rendered from the brand kit in [`docs/brand/`](../docs/brand/README.md).

Releases are built by `.github/workflows/release.yml`, which runs these
same scripts ([development.md](../docs/development.md#cutting-a-release)).
