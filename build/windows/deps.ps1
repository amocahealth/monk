# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
<#
.SYNOPSIS
Install what build\windows\build.ps1 needs, on Windows 10/11 x64 or ARM64.

.DESCRIPTION
With winget: Git, rustup, Visual Studio 2022 Build Tools (the MSVC tools
for x64 and ARM64 and the Windows 11 SDK) and LLVM (clang, which ring needs
on ARM64). Then the toolchain in rust-toolchain.toml and the Rust target,
cargo-packager, and relate. Safe to rerun: it skips what is there. The
Build Tools installer may ask for elevation. WebView2, which monk-app draws
with, ships with Windows 11 (on Windows 10, install the Evergreen runtime).

.PARAMETER Arch
The installer architecture you will build: x64, arm64, or auto (default,
this machine's). Both work from either machine once their tools are in.
#>
[CmdletBinding()]
param(
    [ValidateSet('auto', 'x64', 'arm64')]
    [string] $Arch = 'auto'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Stop-Deps([string] $Message) {
    [Console]::Error.WriteLine("deps: $Message")
    exit 1
}

function Install-Winget([string] $Id, [string[]] $Extra = @()) {
    Write-Host "deps: winget install $Id"
    & winget install --id $Id -e --accept-source-agreements --accept-package-agreements @Extra
    # winget exits non-zero when the package is already installed.
    if ($LASTEXITCODE -ne 0) { Write-Host "deps: winget returned $LASTEXITCODE for $Id (already installed?)" }
}

# Programs installed by winget land on a PATH this session has not read yet.
function Update-SessionPath {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $env:PATH = "$machine;$user;$(Join-Path $env:USERPROFILE '.cargo\bin')"
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Set-Location $root

if ($Arch -eq 'auto') {
    $native = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
    $Arch = if ($native -eq 'ARM64') { 'arm64' } else { 'x64' }
}
$triple = if ($Arch -eq 'arm64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }

if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    Stop-Deps 'winget not found: install "App Installer" from the Microsoft Store, then rerun'
}

if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Install-Winget 'Git.Git' }
if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) { Install-Winget 'Rustlang.Rustup' }

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$haveVc = (Test-Path $vswhere) -and (& $vswhere -latest -products * -requires 'Microsoft.VisualStudio.Component.VC.Tools.ARM64' 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64' -property installationPath)
if (-not $haveVc) {
    $workloads = @(
        '--add', 'Microsoft.VisualStudio.Workload.VCTools',
        '--add', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64',
        '--add', 'Microsoft.VisualStudio.Component.VC.Tools.ARM64',
        '--add', 'Microsoft.VisualStudio.Component.Windows11SDK.22621',
        '--includeRecommended', '--quiet', '--wait', '--norestart'
    ) -join ' '
    Install-Winget 'Microsoft.VisualStudio.2022.BuildTools' @('--override', $workloads)
}

if (-not (Get-Command clang -ErrorAction SilentlyContinue) -and -not (Test-Path (Join-Path $env:ProgramFiles 'LLVM\bin\clang.exe'))) {
    Install-Winget 'LLVM.LLVM'
}

Update-SessionPath
if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) { Stop-Deps 'rustup is still not on PATH: open a new terminal and rerun' }

# The toolchain named in rust-toolchain.toml, with its components, and the target.
& rustup show active-toolchain *> $null
if ($LASTEXITCODE -ne 0) { & rustup toolchain install }
& rustup target add $triple
if ($LASTEXITCODE -ne 0) { Stop-Deps "rustup target add $triple failed" }

if (-not (Get-Command cargo-packager -ErrorAction SilentlyContinue)) {
    & cargo install cargo-packager --version 0.11.8 --locked
    if ($LASTEXITCODE -ne 0) { Stop-Deps 'cargo install cargo-packager failed' }
}

if (-not (Get-Command relate -ErrorAction SilentlyContinue)) {
    # Relate's own installer checks the release signature and SHA-256. Relate
    # has no ARM64 build: if it refuses on ARM64, download
    # relate-windows-amd64.exe from its releases and pass it to build.ps1
    # with -RelateBin (it runs under emulation).
    Write-Host 'deps: installing relate'
    Invoke-RestMethod https://relatedb.ai/install.ps1 | Invoke-Expression
}

Write-Host "deps: done. Open a new terminal, then: pwsh -File build\windows\build.ps1 -Arch $Arch"
