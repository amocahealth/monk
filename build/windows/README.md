# Windows: x64 and ARM64 (Snapdragon)

This builds Monk's Windows installer, using NSIS through cargo-packager,
for:
- **x64** (AMD, Intel), on Windows 10 or 11;
- **ARM64** (Snapdragon X and other Windows on ARM devices), on Windows 11.

The installer puts `monk-app.exe`, `monk.exe` and a bundled `relate.exe`
in `%LOCALAPPDATA%\Monk`, for your user only. It adds Start menu and
desktop shortcuts and an uninstaller, and registers `monk://` links.

These are PowerShell scripts. They run in Windows PowerShell 5.1 or
PowerShell 7 (`pwsh`). Run them from the repository root.

## 1. Prerequisites

```powershell
pwsh -File build\windows\deps.ps1            # or: -Arch x64 / -Arch arm64
```

Using `winget`, this installs:
- Git and rustup;
- **Visual Studio 2022 Build Tools**, with the MSVC tools for x64 and ARM64 and the Windows 11 SDK;
- **LLVM**, for clang.

It then:
- installs the toolchain in `rust-toolchain.toml` and the Rust target (`x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`);
- installs `cargo-packager` 0.11.8;
- installs Relate.

The Build Tools installer may ask for administrator rights. Open a new
terminal afterwards, so that `PATH` includes the new tools.

`monk-app` draws its window with WebView2, which comes with Windows 11. On
Windows 10, install the WebView2 Evergreen runtime if it is missing.

## 2. Build

```powershell
pwsh -File build\windows\build.ps1                         # this machine's architecture
pwsh -File build\windows\build.ps1 -Arch arm64 -Cpu oryon-1 # Snapdragon X only
pwsh -File build\windows\build.ps1 -Cpu znver5              # AMD Zen 5 only
pwsh -File build\windows\build.ps1 -RelateBin C:\tools\relate.exe
```

`-Arch auto`, the default, reads the architecture of Windows itself. It
gives the right answer even when PowerShell runs under emulation.
All the `-Cpu` names are in [build/README.md](../README.md#cpu-tuning).

The script:
1. checks rustup and the Rust target, the MSVC tools for that
   architecture, clang (on ARM64) and `cargo-packager`;
2. checks the Relate to bundle and stages it as
   `target\release\bundled\relate-<triple>.exe`, with its licence notice;
3. runs `cargo build --release`, then `cargo packager --formats nsis`;
4. prints each installer's SHA-256.

The installer is written to
`target\packages\monk-app_<version>_<arch>-setup.exe`.

**Building ARM64 on an x64 PC** works when the ARM64 MSVC tools and the
`aarch64-pc-windows-msvc` target are installed. The script then passes
`--target` to cargo and cargo-packager. Building on the Snapdragon device
itself is simpler and is what CI does.

From Git Bash, `build/package.sh` runs this script for you.

## Relate on ARM64

Relate has no Windows ARM64 build. On ARM64 the script therefore accepts
the **x64** `relate.exe` and says so in the bundled `relate-NOTICE`.
Windows 11 runs it under its x64 emulation, and Monk itself runs natively.
If Relate's installer refuses on ARM64, download
`relate-windows-amd64.exe` from
[Relate's releases](https://github.com/relatedb/relate/releases) and pass
it with `-RelateBin`. See
[ADR 0037](../../docs/adr/0037-arm64-packages.md).

## Install, remove

Run the `-setup.exe`. Packages built here are not signed, so SmartScreen
asks for confirmation: choose **More info**, then **Run anyway**. To use
`monk` in a terminal, add `%LOCALAPPDATA%\Monk` to your user `Path`.
Uninstall from **Settings › Apps**; your vaults are never touched.

## Troubleshooting

- **`clang not found (ring needs it on ARM64)`**: run `deps.ps1`, or
  `winget install LLVM.LLVM`. The script also looks in
  `C:\Program Files\LLVM\bin`.
- **`the MSVC tools for arm64 … are missing`**: in the Visual Studio
  Installer, add *MSVC v143 ARM64/ARM64EC build tools* to the Build Tools.
- **`running scripts is disabled on this system`**: run it as
  `powershell -ExecutionPolicy Bypass -File build\windows\build.ps1`.
- **`link.exe` from Git is found instead of MSVC's**: run the build from
  PowerShell, not Git Bash, or put Git's `usr\bin` after the Visual Studio
  paths.
