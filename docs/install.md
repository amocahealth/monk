# Install

Three ways to get Monk: a release package, a package you build yourself, or
a build from source. Every package holds the desktop app (`monk-app`) and
the `monk` CLI, and bundles [Relate](https://relatedb.ai): the release
packages always, the Arch Linux package when a `relate` is found at build
time.

## From a release

No version has been released yet: the release workflow is written but has
not run (PLAN.md, phase 4.5). Until then, build a package or build from
source (below). Each tagged version will carry, on the
[releases page](https://github.com/amocahealth/monk/releases):

- Ubuntu/Debian `.deb` files for amd64 (AMD, Intel) and arm64 (Snapdragon);
- a macOS `.dmg` (Apple silicon);
- Windows installers for x64 and ARM64 (Snapdragon);
- `SHA256SUMS` for all of them.

Check the download, then install it:

```bash
sha256sum -c SHA256SUMS --ignore-missing
sudo apt install ./monk_*_$(dpkg --print-architecture).deb    # Ubuntu
```

On macOS, open the `.dmg`; on Windows, run the installer. Platform notes:
[app.md](app.md#install-on-ubuntu),
[macOS and Windows](app.md#install-on-macos-and-windows).

## Build a package yourself

[`build/`](../build/README.md) has one folder per system. Each has a
`deps` script, which installs the tools once, and a `build` script, which
makes the package. Each package is built on the machine, and CPU
architecture, it is for:

| System | CPU | Commands |
|---|---|---|
| CachyOS, Arch Linux | x86_64 (AMD, Intel) | `build/arch/deps.sh && build/arch/build.sh --cachyos` |
| Arch Linux ARM | aarch64 (Snapdragon) | `build/arch/deps.sh && build/arch/build.sh` |
| Ubuntu 22.04+, Debian 12+ | amd64 or arm64 | `build/ubuntu/deps.sh && build/ubuntu/build.sh` |
| Windows 10/11 | x64 or ARM64 | `pwsh -File build\windows\deps.ps1`, then `pwsh -File build\windows\build.ps1` |
| macOS | Apple silicon or Intel | `build/macos/build.sh` |

Then install what it built:

```bash
sudo pacman -U target/arch/monk-*-$(uname -m).pkg.tar.zst                      # CachyOS, Arch
sudo apt install ./target/debian/monk_*_$(dpkg --print-architecture).deb       # Ubuntu
```

On Windows, run `target\packages\monk-app_<version>_<arch>-setup.exe`.

`--cpu` (`-Cpu` on Windows) tunes a package for one CPU family, for
example `znver5` for AMD Ryzen 9000 or `oryon-1` for Snapdragon X. A tuned
package does not run on older CPUs
([CPU tuning](../build/README.md#cpu-tuning)). On Windows on ARM, the
bundled Relate is the x64 build, run under emulation: Relate has no ARM64
build for Windows ([ADR 0037](adr/0037-arm64-packages.md)).

## From source

Needs Rust 1.101+ and the `relate` CLI on your `PATH`.

```bash
curl -sSfL https://relatedb.ai/install.sh | bash   # checks signature and SHA-256 first
relate --version

git clone https://github.com/amocahealth/monk && cd monk
cargo install --path crates/monk-cli               # `monk`
cargo install --path crates/monk-desktop           # `monk-app`, optional
monk doctor                                        # checks the toolchain
```

Next: [quick start](quick-start.md).
