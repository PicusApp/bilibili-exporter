# Builds the release .exe and packages it with Inno Setup into target\installer\.
# Usage: powershell -File installer\build.ps1 [-SkipBuild]
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $SkipBuild) {
    cargo build --release
    if ($LASTEXITCODE) { throw 'cargo build --release failed' }
}

$version = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).packages[0].version
if (-not $version) { throw 'Could not read the package version from Cargo.toml' }

$iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc -and (Get-Command ISCC.exe -ErrorAction SilentlyContinue)) { $iscc = 'ISCC.exe' }
if (-not $iscc) { throw "Inno Setup 6 not found. Install it with: winget install --id JRSoftware.InnoSetup -e" }

& $iscc /Qp "/DMyAppVersion=$version" (Join-Path $PSScriptRoot 'bilibili-exporter.iss')
if ($LASTEXITCODE) { throw 'ISCC failed' }

$setup = Join-Path $root "target\installer\Bilibili-Exporter-$version-x64-Setup.exe"
Write-Host "Installer: $setup"
