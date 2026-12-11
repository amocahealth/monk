# Install

Three ways to get Monk: a release package, a package you build yourself, or
a build from source. Every package holds the desktop app (`monk-app`), the
`monk` CLI and a bundled copy of [Relate](https://relatedb.ai).

## From a release

Each tagged version on the
[releases page](https://github.com/amocahealth/monk-note/releases) carries:

- an Ubuntu/Debian `.deb` (amd64);
- a macOS `.dmg` (Apple silicon);
- a Windows installer;
- `SHA256SUMS` for all of them.

Check the download, then install it:

```bash
sha256sum -c SHA256SUMS --ignore-missing
sudo apt install ./monk_*_amd64.deb      # Ubuntu
```

On macOS open the `.dmg`; on Windows run the installer. Platform notes:
[app.md](app.md#install-on-ubuntu),
[macOS and Windows](app.md#install-on-macos-and-windows).

## Build a package yourself

`scripts/package.sh` builds the package for the machine it runs on. It needs
`relate` on `PATH`, plus `cargo-deb` on Linux or `cargo-packager` elsewhere.
On Ubuntu:

```bash
scripts/package.sh
sudo apt install ./target/debian/monk_*_amd64.deb
```

On Arch Linux or CachyOS, `scripts/package-arch.sh` builds a pacman package.
`--cachyos` makes an x86-64-v3/v4 build
([app.md](app.md#install-on-arch-linux-and-cachyos)):

```bash
scripts/package-arch.sh --cachyos
sudo pacman -U target/arch/monk-*.pkg.tar.zst
```

## From source

Needs Rust 1.101+ and the `relate` CLI on your `PATH`.

```bash
curl -sSfL https://relatedb.ai/install.sh | bash   # checks signature and SHA-256 first
relate --version

git clone https://github.com/amocahealth/monk-note && cd monk-note
cargo install --path crates/monk-cli               # `monk`
cargo install --path crates/monk-desktop           # `monk-app`, optional
monk doctor                                        # checks the toolchain
```

Next: [quick start](quick-start.md).
