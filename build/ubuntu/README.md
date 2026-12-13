# Ubuntu and Debian

This builds Monk's `.deb` for Ubuntu 22.04+ and Debian 12+, on:
- **amd64** (AMD, Intel);
- **arm64** (Snapdragon and other ARM64).

The package is for the architecture of the machine that builds it. Build
an arm64 package on an arm64 machine or CI runner; this script does not
cross-compile.

The package contains:
- `monk-app` and `monk` in `/usr/bin`;
- a bundled `relate` in `/usr/lib/monk/`;
- the desktop entry, which also registers `monk://` links;
- the icons.

It depends on the libraries of the release it was built on. Build on the
oldest Ubuntu you will install it on; the releases use 22.04.

## 1. Prerequisites

```bash
build/ubuntu/deps.sh
```

This script installs:
- with apt: `build-essential`, `pkg-config`, `dpkg-dev`, and the app's development libraries (`libssl-dev`, `libgtk-3-dev`, `libwebkit2gtk-4.1-dev`, `libxdo-dev`);
- rustup, with the toolchain in `rust-toolchain.toml`;
- `cargo-deb` 3.8.0 (the version the release uses);
- Relate, if it is missing, into `~/.local/bin`.

## 2. Build

```bash
build/ubuntu/build.sh                 # any amd64 or arm64 CPU
build/ubuntu/build.sh --cpu znver4    # AMD Zen 4 only (Ryzen 7000)
build/ubuntu/build.sh --cpu oryon-1   # Snapdragon X only
build/ubuntu/build.sh -- --deb-revision 2   # options after -- go to cargo deb
RELATE_BIN=~/bin/relate build/ubuntu/build.sh
```

All the `--cpu` names are in [build/README.md](../README.md#cpu-tuning).

The package is written to one of:
- `target/debian/monk_<version>-1_<arch>.deb`;
- `target/debian/monk_<version>-1_<arch>-<cpu>.deb`, for a tuned build.

Switching between the default and a tuned build rebuilds `target/release`,
so a default package never contains tuned binaries.

## 3. Install, inspect, remove

```bash
sudo apt install ./target/debian/monk_*_$(dpkg --print-architecture).deb
dpkg-deb --info target/debian/monk_*.deb       # control fields, Depends
dpkg-deb --contents target/debian/monk_*.deb   # files and modes
sudo apt remove monk                           # your vaults are never touched
```

The package recommends `libayatana-appindicator3-1`, which provides the
tray icon. Without it, the app runs with no tray icon.

## Troubleshooting

- **`the webkit2gtk-4.1 development files are missing`**: run `deps.sh`.
  Ubuntu 20.04 has no WebKitGTK 4.1; use 22.04 or later.
- **`… is a linux x86_64 build; this package needs linux aarch64`**: the
  `relate` on `PATH` is for another architecture. Install Relate on this
  machine, or point `RELATE_BIN` at `relate-linux-arm64`.
- **A tuned package will not start** (`Illegal instruction`): it was built
  for a newer CPU than this one. Rebuild without `--cpu`.
- **Snapdragon X on Linux**: support for the laptop itself depends on the
  kernel and image your Ubuntu runs. Monk needs a working arm64 desktop
  with WebKitGTK.
