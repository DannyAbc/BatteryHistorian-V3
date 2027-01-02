# Copyright 2026 CXL
# SPDX-License-Identifier: Apache-2.0
# 构建 BH-V3 Windows 桌面版（bhistorian.exe + bh-vendor-convert.exe + bh-desktop.exe）。
# 用法：powershell -ExecutionPolicy Bypass -File tools/build_windows_desktop.ps1 [-SkipRustBuild] [-SkipLauncherBuild] [-NoZip] [-Label <asset-label>]
param(
    [switch]$SkipRustBuild,
    [switch]$SkipLauncherBuild,
    [switch]$NoZip,
    [string]$Label = "",
    [string]$Commit = ""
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

$Version = (Select-String -Path (Join-Path $BhDir "Cargo.toml") -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $Version) { throw "cannot read workspace version from bhistorian/Cargo.toml" }
$LauncherVersion = (Select-String -Path (Join-Path $LauncherDir "Cargo.toml") -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($LauncherVersion -ne $Version) { throw "version mismatch: bhistorian=$Version launcher=$LauncherVersion" }
if (-not $Commit) {
    try { $Commit = (git -C $Root rev-parse HEAD 2>$null).Trim() } catch { $Commit = "unknown" }
}
if (-not $Commit) { $Commit = "unknown" }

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
foreach ($doc in @("LICENSE", "NOTICE")) {
    $src = Join-Path $Root $doc
    if (Test-Path $src) { Copy-Item -Force $src (Join-Path $AppDir $doc) }
}

$rustc = (rustc --version)
$builtAt = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ")
$buildInfo = [ordered]@{
    app = "BH-V3"
    version = $Version
    release_tag = $Label
    git_commit = $Commit
    build_time_utc = $builtAt
    architecture = "windows-x64"
    target_triple = "x86_64-pc-windows-msvc"
    rust_version = $rustc
}
$buildInfoJson = ($buildInfo | ConvertTo-Json -Depth 4) + "`n"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText((Join-Path $AppDir "BUILD-INFO.json"), $buildInfoJson, $utf8NoBom)
if ($Label) {
    [System.IO.File]::WriteAllText((Join-Path $DistDir "BUILD-INFO-windows.json"), $buildInfoJson, $utf8NoBom)
}

$appFiles = Get-ChildItem -Path $AppDir -File | Sort-Object Name
$sumLines = @()
foreach ($f in $appFiles) {
    if ($f.Name -eq "SHA256SUMS.txt") { continue }
    $h = (Get-FileHash -Algorithm SHA256 $f.FullName).Hash.ToLower()
    $sumLines += "$h  $($f.Name)"
}
[System.IO.File]::WriteAllText((Join-Path $AppDir "SHA256SUMS.txt"), (($sumLines -join "`n") + "`n"), $utf8NoBom)

if (-not $NoZip) {
    $zipName = if ($Label) { "BH-V3-$Label-windows-x64.zip" } else { "BH-V3-win-x64.zip" }
    $zipPath = Join-Path $DistDir $zipName
    if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
    Compress-Archive -Path (Join-Path $AppDir "*") -DestinationPath $zipPath
    $hash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLower()
    $sidecar = "$zipName.sha256"
    [System.IO.File]::WriteAllText((Join-Path $DistDir $sidecar), "$hash  $zipName`n", $utf8NoBom)
    if ($Label) {
        [System.IO.File]::WriteAllText((Join-Path $DistDir "SHA256SUMS-windows.txt"), "$hash  $zipName`n", $utf8NoBom)
    }
    Write-Host "zip: $zipPath"
    Write-Host "sha256: $hash"
}

Write-Host "version: $Version"
Write-Host "done: $AppDir"
