# CachyOS, Arch Linux and Arch Linux ARM

This builds a pacman package from this checkout, for:
- **CachyOS** and **Arch Linux** on x86_64 (AMD, Intel);
- **Arch Linux ARM** on aarch64, for example a Snapdragon X laptop.

CachyOS has no ARM edition, so on Snapdragon use Arch Linux ARM.

The package contains:
- `monk-app` and `monk` in `/usr/bin`;
- the desktop entry, which also registers `monk://` links;
- the icons;
- a bundled `relate` in `/usr/lib/monk/`, when one is found at build time.

It is built from the working tree, not a source tarball, so it is not an
AUR package.

## 1. Prerequisites

```bash
build/arch/deps.sh
```

This script installs:
- `base-devel`, `git`, `curl`, `pkgconf`;
- the app's libraries: `openssl`, `gtk3`, `webkit2gtk-4.1`, `xdotool` (libxdo, for the tray and menus) and `libayatana-appindicator` (the tray icon);
- `rustup`, with the toolchain in `rust-toolchain.toml`;
- Relate, if it is missing, into `~/.local/bin`.

If pacman's `rust` package is installed, replace it with `rustup` first
(`sudo pacman -S rustup`). The `rust` package ignores the toolchain this
repository pins.

## 2. Build

```bash
build/arch/build.sh               # any x86_64 CPU (x86-64), or any aarch64 CPU (generic)
build/arch/build.sh --cachyos     # CachyOS: x86-64-v3 or v4, whichever this CPU runs
build/arch/build.sh --cpu znver5  # AMD Zen 5 only (Ryzen 9000)
build/arch/build.sh --cpu oryon-1 # Snapdragon X only
RELATE_BIN=~/bin/relate build/arch/build.sh
```

All the `--cpu` names are in [build/README.md](../README.md#cpu-tuning).

The script:
1. checks the tools and libraries;
2. stages Relate, checking that it is a Linux build for this architecture;
3. runs `makepkg` on [`PKGBUILD`](PKGBUILD).

The PKGBUILD sets its own `RUSTFLAGS`. CachyOS's `makepkg.conf` asks for
`target-cpu=native`, but a package should run on the CPU it names, so the
PKGBUILD overrides that. Each CPU choice builds in its own
`target/arch-<arch>-<cpu>/`, so switching between them does not rebuild
from scratch. The package's `check()` runs `monk --version`.

The package is written to `target/arch/monk-<version>-1-<arch>.pkg.tar.zst`,
and its description names the CPU it was built for.

## 3. Install, inspect, remove

```bash
sudo pacman -U target/arch/monk-*-$(uname -m).pkg.tar.zst
pacman -Qi monk                     # "Description" names the CPU it was built for
pacman -Qlp target/arch/monk-*.pkg.tar.zst   # files, before installing
sudo pacman -R monk                 # your vaults are never touched
```

## Troubleshooting

- **`missing xdotool …`**: `monk-app` links libxdo. Run `deps.sh`.
- **`no relate found`**: the package still builds, and Monk then uses a
  `relate` on `PATH`. Install Relate, or set `RELATE_BIN`, to bundle one.
- **`this CPU runs neither x86-64-v3 nor v4`**: build without `--cachyos`.
- **A tuned package will not start** (`Illegal instruction`): it was built
  for a newer CPU than this one. Rebuild with the default.
- **Snapdragon X on Linux**: support for the laptop itself (display,
  Wi-Fi, suspend) depends on the kernel and the distribution, not on Monk.
  Monk needs a working aarch64 system with WebKitGTK.
