# Copyright 2026 CXL
# SPDX-License-Identifier: Apache-2.0
# 构建 BH-V3 Windows 桌面版（bhistorian.exe + bh-vendor-convert.exe + bh-desktop.exe）。
# 用法：powershell -ExecutionPolicy Bypass -File tools/build_windows_desktop.ps1 [-SkipRustBuild] [-SkipLauncherBuild] [-NoZip]
param(
    [switch]$SkipRustBuild,
    [switch]$SkipLauncherBuild,
    [switch]$NoZip
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$BhDir = Join-Path $Root "bhistorian"
$LauncherDir = Join-Path $Root "windows\launcher"
$DistDir = Join-Path $Root "dist\windows"
$AppDir = Join-Path $DistDir "BH-V3"

if (-not $SkipRustBuild) {
    Write-Host "[1/3] cargo build --release (bhistorian + bh-vendor-convert)"
    Push-Location $BhDir
    try {
        cargo build --release --bin bhistorian --bin bh-vendor-convert
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
    } finally {
        Pop-Location
    }
}

if (-not $SkipLauncherBuild) {
    Write-Host "[2/3] cargo build --release (bh-desktop launcher)"
    Push-Location $LauncherDir
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "launcher build failed ($LASTEXITCODE)" }
    } finally {
        Pop-Location
    }
}

Write-Host "[3/3] assemble $AppDir"
if (Test-Path $AppDir) { Remove-Item -Recurse -Force $AppDir }
New-Item -ItemType Directory -Force -Path $AppDir | Out-Null
$outputs = @(
    (Join-Path $BhDir "target\release\bhistorian.exe"),
    (Join-Path $BhDir "target\release\bh-vendor-convert.exe"),
    (Join-Path $LauncherDir "target\release\bh-desktop.exe")
)
foreach ($file in $outputs) {
    if (-not (Test-Path $file)) { throw "missing build output: $file" }
    Copy-Item -Force $file (Join-Path $AppDir (Split-Path -Leaf $file))
}

if (-not $NoZip) {
    $zipPath = Join-Path $DistDir "BH-V3-win-x64.zip"
    if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
    Compress-Archive -Path (Join-Path $AppDir "*") -DestinationPath $zipPath
    $hash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLower()
    Set-Content -Path "$zipPath.sha256" -Value "$hash  BH-V3-win-x64.zip" -Encoding ascii
    Write-Host "zip: $zipPath"
    Write-Host "sha256: $hash"
}

Write-Host "done: $AppDir"
