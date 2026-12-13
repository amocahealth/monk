# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
<#
.SYNOPSIS
Build Monk's Windows installer for x64 (AMD, Intel) or ARM64 (Snapdragon).

.DESCRIPTION
Builds monk-app.exe and monk.exe in release mode and packs them, with a
bundled relate.exe (docs/adr/0017-distribution-and-the-relate-dependency.md),
into an NSIS installer with cargo-packager:

    target\packages\monk-app_<version>_<arch>-setup.exe

Relate publishes no Windows ARM64 build, so an ARM64 installer bundles the
x64 relate.exe, which Windows 11 runs under emulation (docs/adr/0037-arm64-packages.md).
Install the prerequisites first with build\windows\deps.ps1. See
build\windows\README.md.

.PARAMETER Arch
x64, arm64, or auto (default): the architecture of Windows itself, even
when this PowerShell runs under emulation.

.PARAMETER Cpu
Tune for one CPU (rustc's target-cpu). x64: x86-64 (default), x86-64-v3,
x86-64-v4, znver4, znver5, native. arm64: generic (default), oryon-1
(Snapdragon X Elite / X Plus), native.

.PARAMETER RelateBin
The relate.exe to bundle. Default: $env:RELATE_BIN, else relate on PATH.

.EXAMPLE
pwsh -File build\windows\build.ps1
.EXAMPLE
pwsh -File build\windows\build.ps1 -Arch arm64 -Cpu oryon-1
#>
[CmdletBinding()]
param(
    [ValidateSet('auto', 'x64', 'arm64')]
    [string] $Arch = 'auto',
    [string] $Cpu = '',
    [string] $RelateBin = $env:RELATE_BIN,
    # Passed on to cargo packager.
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $PackagerArgs = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Stop-Build([string] $Message) {
    [Console]::Error.WriteLine("build: $Message")
    exit 1
}

# Run a native program; stop when it fails.
function Invoke-Checked([string] $Program, [string[]] $Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { Stop-Build "$Program $($Arguments -join ' ') failed ($LASTEXITCODE)" }
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Set-Location $root

# The machine's own architecture. The registry value is the native one even
# for an emulated (x64) PowerShell on ARM64, where PROCESSOR_ARCHITECTURE lies.
if ($Arch -eq 'auto') {
    $native = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
    switch ($native) {
        'AMD64' { $Arch = 'x64' }
        'ARM64' { $Arch = 'arm64' }
        default { Stop-Build "unsupported Windows architecture ${native}: Monk builds for x64 and arm64" }
    }
}
if ($Arch -eq 'arm64') {
    $triple = 'aarch64-pc-windows-msvc'; $relateArch = 'aarch64'; $vcComponent = 'Microsoft.VisualStudio.Component.VC.Tools.ARM64'
    $cpus = @('generic', 'oryon-1', 'native'); $defaultCpu = 'generic'
} else {
    $triple = 'x86_64-pc-windows-msvc'; $relateArch = 'x86_64'; $vcComponent = 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
    $cpus = @('x86-64', 'x86-64-v3', 'x86-64-v4', 'znver4', 'znver5', 'native'); $defaultCpu = 'x86-64'
}
if (-not $Cpu) { $Cpu = $defaultCpu }
if ($cpus -notcontains $Cpu) { Stop-Build "-Cpu ${Cpu}: use one of $($cpus -join ', ') for $Arch" }

# --- Tools ------------------------------------------------------------------
foreach ($tool in 'cargo', 'rustc', 'rustup') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { Stop-Build "$tool not found: run build\windows\deps.ps1" }
}
$hostTriple = ((& rustc -vV) | Select-String '^host: (.+)$').Matches[0].Groups[1].Value.Trim()
if ($hostTriple -ne $triple -and -not ((& rustup target list --installed) -contains $triple)) {
    Stop-Build "the Rust target $triple is missing: rustup target add $triple"
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not (Test-Path $vswhere)) { Stop-Build 'Visual Studio Build Tools not found: run build\windows\deps.ps1' }
$vs = & $vswhere -latest -products * -requires $vcComponent -property installationPath
if (-not $vs) { Stop-Build "the MSVC tools for $Arch ($vcComponent) are missing: run build\windows\deps.ps1" }

# ring (TLS) builds its ARM64 assembly with clang.
if ($Arch -eq 'arm64' -and -not (Get-Command clang -ErrorAction SilentlyContinue)) {
    $llvm = Join-Path $env:ProgramFiles 'LLVM\bin'
    if (Test-Path (Join-Path $llvm 'clang.exe')) { $env:PATH = "$llvm;$env:PATH" }
    else { Stop-Build 'clang not found (ring needs it on ARM64): run build\windows\deps.ps1, or winget install LLVM.LLVM' }
}

if (-not (Get-Command cargo-packager -ErrorAction SilentlyContinue)) {
    Stop-Build 'cargo-packager is missing: cargo install cargo-packager --version 0.11.8 --locked'
}

# --- Relate -----------------------------------------------------------------
if (-not $RelateBin) {
    $found = Get-Command relate -ErrorAction SilentlyContinue
    if ($found) { $RelateBin = $found.Source }
}
if (-not $RelateBin -or -not (Test-Path $RelateBin)) {
    Stop-Build 'no relate to bundle: install it (https://relatedb.ai) or pass -RelateBin'
}
$info = (& $RelateBin --version --json | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { Stop-Build "$RelateBin --version --json failed" }
$relate = $info | ConvertFrom-Json
$rArch = switch ($relate.arch) { 'amd64' { 'x86_64' } 'arm64' { 'aarch64' } default { $relate.arch } }
$emulated = $false
if ($relate.os -ne 'windows') { Stop-Build "$RelateBin is a $($relate.os) build; this package needs windows ($info)" }
if ($rArch -ne $relateArch) {
    # No Windows ARM64 relate exists: the x64 one runs under emulation.
    if ($Arch -eq 'arm64' -and $rArch -eq 'x86_64') { $emulated = $true }
    else { Stop-Build "$RelateBin is a $rArch build; this package needs $relateArch ($info)" }
}
if ($relate.license -notlike 'Apache*') { Stop-Build "relate reports licence '$($relate.license)'; ADR 0017 covers Apache 2.0 only" }
if (-not $relate.version) { Stop-Build "cannot read relate's version from: $info" }

$bundled = Join-Path $root 'target\release\bundled'
New-Item -ItemType Directory -Force $bundled | Out-Null
Copy-Item $RelateBin (Join-Path $bundled "relate-$triple.exe") -Force
$note = ''
if ($emulated) {
    $note = "`r`nThis copy is the x86_64 build of Relate: there is no Windows ARM64 build,`r`nso it runs under Windows' emulation."
}
@"
Monk bundles the Relate graph engine, version $($relate.version), beside its
own programs. Monk runs it only when no ``relate`` is on PATH, so a Relate
you install yourself takes over.$note

Relate is licensed under the Apache License, Version 2.0. The full text
is in relate-LICENSE.txt, beside monk-app.exe.

Source and releases: https://github.com/relatedb/relate
"@ | Set-Content -Encoding ascii (Join-Path $bundled 'relate-NOTICE')

# --- Build and package ------------------------------------------------------
if ($Cpu -ne $defaultCpu) { $env:RUSTFLAGS = "-C target-cpu=$Cpu" } else { Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue }
# A build for this toolchain's own triple goes to target\release, which is
# where cargo-packager looks; another architecture needs --target on both.
$targetArgs = @()
if ($hostTriple -ne $triple) { $targetArgs = @('--target', $triple) }

Write-Host "build: monk and monk-app (release, $triple, target-cpu $Cpu)"
Invoke-Checked 'cargo' (@('build', '--release', '--locked', '-p', 'monk-cli', '-p', 'monk-desktop') + $targetArgs)

Write-Host "build: packaging nsis (bundling relate $($relate.version) from $RelateBin$(if ($emulated) { ', emulated' }))"
Invoke-Checked 'cargo' (@('packager', '--release', '-p', 'monk-desktop', '--formats', 'nsis') + $targetArgs + $PackagerArgs)

Write-Host ''
Get-ChildItem (Join-Path $root 'target\packages') -Filter '*-setup.exe' | ForEach-Object {
    $hash = (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower()
    Write-Host "build: $($_.FullName)"
    Write-Host "$hash  $($_.Name)"
}
