<#
.SYNOPSIS
  BH-Restructure offline report generator (default: v2 UI + auto vendor convert + single-extract orchestration).
.DESCRIPTION
  Default behavior:
    1) If bh-vendor-convert is available and -NoVendor is not set, run read-only probe first. When a vendor family
       matches (e.g. xiaomi.mca), resolve IANA timezone (-Timezone flag first, else read-only persist.sys.timezone
       from the bugreport getprop section; never silently guess a default timezone) and run convert, then
       analyze --vendor-extension. Non-vendor inputs or convert failures degrade cleanly without failing the report.
    2) Run bhistorian export --format html --ui-v2 --history-input <input> so one extract pass derives Power Insights,
       Timeline, and all read-time panels. Pass -ExtraSnapshots for multi-snapshot per-app mAh deltas.
  Browser open policy:
    Calling this script directly defaults to NOT opening a browser window: pass -Open to open it after success.
    -NoOpen overrides -Open (kept for backward compatibility with existing scripts/muscle memory).
    tools\bh-report.cmd passes -Open explicitly before %* so drag-and-drop / terminal .cmd calls keep opening
    the report automatically, while `bh-report.cmd <zip> -NoOpen` suppresses opening.
  Compatibility:
    -LegacyUi reproduces the legacy export flags (--history-input + --job-pairs-input, no --ui-v2).
    All original positional/named parameters keep their original names and positions.
.EXAMPLE
  tools\bh-report.cmd D:\path\bugreport-xxx.zip
.EXAMPLE
  tools\bh-report.cmd D:\path\bugreport-1.zip D:\out -Timezone Asia/Shanghai -ExtraSnapshots D:\path\bugreport-2.zip
#>
param(
    [Parameter(Position = 0)][string]$InputPath = "",
    [Parameter(Position = 1)][string]$OutDir = "",
    [string]$PowerMonitorPath = "",
    [string]$KernelTracePath = "",
    [string]$KernelDevice = "",
    [string]$Timezone = "",
    [string[]]$ExtraSnapshots = @(),
    [string]$SampleOrigin = "",
    [switch]$NoVendor,
    [switch]$LegacyUi,
    [switch]$NoOpen,
    [switch]$Open
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot

function Read-BugreportPropsFromStream {
    param([System.IO.Stream]$Stream, [int64]$MaxBytes = 536870912)
    $ms = New-Object System.IO.MemoryStream
    try {
        $buf = New-Object byte[] 1048576
        $total = 0L
        while ($true) {
            $n = $Stream.Read($buf, 0, $buf.Length)
            if ($n -le 0) { break }
            $ms.Write($buf, 0, $n)
            $total += $n
            if ($total -gt $MaxBytes) {
                return @("", "")
            }
        }
        $text = [System.Text.Encoding]::UTF8.GetString($ms.ToArray())
        $tz = ""
        $dev = ""
        $m = [regex]::Match($text, '\[persist\.sys\.timezone\]:\s*\[([^\]]+)\]')
        if ($m.Success) { $tz = $m.Groups[1].Value.Trim() }
        $md = [regex]::Match($text, '\[ro\.product\.device\]:\s*\[([^\]]+)\]')
        if ($md.Success) { $dev = $md.Groups[1].Value.Trim() }
        return @($tz, $dev)
    } finally {
        $ms.Dispose()
    }
}

function Get-BugreportTimezoneAndDevice {
    param([string]$Path)
    try {
        $item = Get-Item -LiteralPath $Path
        if ($item.PSIsContainer) {
            $txt = Get-ChildItem -LiteralPath $Path -Filter "bugreport-*.txt" -File -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($null -ne $txt) {
                $fs = [System.IO.File]::OpenRead($txt.FullName)
                try { return (Read-BugreportPropsFromStream -Stream $fs) } finally { $fs.Dispose() }
            }
            return @("", "")
        }
        if ($item.Extension -ieq ".zip") {
            Add-Type -AssemblyName System.IO.Compression.FileSystem -ErrorAction Stop
            $zip = [System.IO.Compression.ZipFile]::OpenRead($item.FullName)
            try {
                $entry = $zip.Entries | Where-Object { $_.Name -like 'bugreport-*.txt' -and $_.FullName -notlike 'FS/*' } | Sort-Object Length -Descending | Select-Object -First 1
                if ($null -eq $entry) {
                    $entry = $zip.Entries | Where-Object { $_.FullName -like "*.txt" -and $_.Length -gt 1000000 } | Sort-Object Length -Descending | Select-Object -First 1
                }
                if ($null -ne $entry) {
                    $es = $entry.Open()
                    try { return (Read-BugreportPropsFromStream -Stream $es) } finally { $es.Dispose() }
                }
            } finally {
                $zip.Dispose()
            }
            return @("", "")
        }
        if ($item.Extension -ieq ".txt") {
            $fs = [System.IO.File]::OpenRead($item.FullName)
            try { return (Read-BugreportPropsFromStream -Stream $fs) } finally { $fs.Dispose() }
        }
    } catch {
        Write-Host "Note: skipped reading bugreport props for vendor timezone ($($_.Exception.Message))"
    }
    return @("", "")
}

function ConvertTo-NativeArgString {
    param([string[]]$Arguments)
    $parts = foreach ($a in $Arguments) {
        if ($null -eq $a) { '""'; continue }
        if ($a.Length -gt 0 -and $a -notmatch '[\s"]') { $a; continue }
        $escaped = [regex]::Replace($a, '(\\*)"', '$1$1\"')
        $escaped = [regex]::Replace($escaped, '(\\+)$', '$1$1')
        '"' + $escaped + '"'
    }
    return ($parts -join ' ')
}

function Invoke-NativeRaw {
    param(
        [string]$FilePath,
        [string[]]$Arguments,
        [string]$StdoutPath,
        [string]$StderrPath
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.Arguments = ConvertTo-NativeArgString -Arguments $Arguments
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $p = New-Object System.Diagnostics.Process
    $p.StartInfo = $psi
    $fsOut = $null
    $fsErr = $null
    try {
        [void]$p.Start()
        $fsOut = [System.IO.File]::Open($StdoutPath, [System.IO.FileMode]::Create, [System.IO.FileAccess]::Write, [System.IO.FileShare]::Read)
        $fsErr = [System.IO.File]::Open($StderrPath, [System.IO.FileMode]::Create, [System.IO.FileAccess]::Write, [System.IO.FileShare]::Read)
        $tOut = $p.StandardOutput.BaseStream.CopyToAsync($fsOut)
        $tErr = $p.StandardError.BaseStream.CopyToAsync($fsErr)
        $p.WaitForExit()
        [System.Threading.Tasks.Task]::WaitAll(@($tOut, $tErr))
        $fsOut.Flush()
        $fsErr.Flush()
        return $p.ExitCode
    } finally {
        if ($null -ne $fsOut) { $fsOut.Dispose() }
        if ($null -ne $fsErr) { $fsErr.Dispose() }
        $p.Dispose()
    }
}

if ([string]::IsNullOrWhiteSpace($InputPath)) {
    Write-Host "BH-Restructure offline report generator"
    Write-Host "Drag a bugreport (.zip or .txt) onto tools\bh-report.cmd, or type its path below."
    $InputPath = Read-Host "Bugreport path"
}
$InputPath = $InputPath.Trim().Trim('"')
if (-not (Test-Path -LiteralPath $InputPath)) {
    Write-Host "ERROR: Input path not found: $InputPath"
    exit 2
}
$InputPath = (Resolve-Path -LiteralPath $InputPath).Path
foreach ($PathPair in @(
    @("PowerMonitorPath", $PowerMonitorPath),
    @("KernelTracePath", $KernelTracePath)
)) {
    $Name = $PathPair[0]
    $Path = $PathPair[1]
    if (-not [string]::IsNullOrWhiteSpace($Path)) {
        if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
            Write-Host "ERROR: $Name file not found: $Path"
            exit 2
        }
        Set-Variable -Name $Name -Value (Resolve-Path -LiteralPath $Path).Path
    }
}
if ([string]::IsNullOrWhiteSpace($KernelTracePath) -xor [string]::IsNullOrWhiteSpace($KernelDevice)) {
    Write-Host "ERROR: KernelTracePath and KernelDevice must be provided together."
    exit 2
}
function Resolve-MainBugreportFile {
    param([string]$Path)
    $item = Get-Item -LiteralPath $Path
    if (-not $item.PSIsContainer) { return $item.FullName }
    $cand = Get-ChildItem -LiteralPath $item.FullName -Filter "bugreport-*.txt" -File -ErrorAction SilentlyContinue |
        Sort-Object Length -Descending | Select-Object -First 1
    if ($null -ne $cand) { return $cand.FullName }
    $me = Join-Path $item.FullName "main_entry.txt"
    if (Test-Path -LiteralPath $me -PathType Leaf) {
        $entry = (Get-Content -LiteralPath $me -Raw -Encoding UTF8).Trim()
        if ($entry -notmatch '[/\\]' -or (Test-Path -LiteralPath (Join-Path $item.FullName $entry) -PathType Leaf)) {
            $p = Join-Path $item.FullName $entry
            if (Test-Path -LiteralPath $p -PathType Leaf) { return (Resolve-Path -LiteralPath $p).Path }
        }
    }
    $big = Get-ChildItem -LiteralPath $item.FullName -Filter "*.txt" -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Length -gt 1048576 } | Sort-Object Length -Descending | Select-Object -First 1
    if ($null -ne $big) { return $big.FullName }
    return $null
}

$AnalyzeInput = Resolve-MainBugreportFile -Path $InputPath
if ([string]::IsNullOrWhiteSpace($AnalyzeInput)) {
    Write-Host "ERROR: Cannot find main bugreport-*.txt in directory: $InputPath"
    exit 2
}
if ($AnalyzeInput -ne $InputPath) {
    Write-Host "[dir] analyze/history input resolved to main file: $AnalyzeInput"
}

$ResolvedExtraSnapshots = @()
foreach ($RawSnap in $ExtraSnapshots) {
    if ([string]::IsNullOrWhiteSpace($RawSnap)) { continue }
    $partsToResolve = @($RawSnap)
    if (-not (Test-Path -LiteralPath $RawSnap) -and $RawSnap.Contains(",")) {
        $partsToResolve = @($RawSnap.Split(",") | ForEach-Object { $_.Trim() } | Where-Object { $_ -ne "" })
    }
    foreach ($Snap in $partsToResolve) {
        if (-not (Test-Path -LiteralPath $Snap)) {
            Write-Host "ERROR: ExtraSnapshots path not found: $Snap"
            exit 2
        }
        $resolvedSnap = (Resolve-Path -LiteralPath $Snap).Path
        $resolvedSnapFile = Resolve-MainBugreportFile -Path $resolvedSnap
        if ([string]::IsNullOrWhiteSpace($resolvedSnapFile)) {
            Write-Host "ERROR: Cannot resolve main bugreport file for ExtraSnapshots: $Snap"
            exit 2
        }
        $ResolvedExtraSnapshots += $resolvedSnapFile
    }
}

$Candidates = @(
    (Join-Path $RepoRoot "bhistorian\target\debug\bhistorian.exe"),
    (Join-Path $RepoRoot "bhistorian\target\release\bhistorian.exe")
) | Where-Object { Test-Path -LiteralPath $_ }
$Exe = $null
if ($Candidates.Count -gt 0) {
    $Exe = ($Candidates | ForEach-Object { Get-Item -LiteralPath $_ } | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
}
if ([string]::IsNullOrWhiteSpace($Exe) -or -not (Test-Path -LiteralPath $Exe)) {
    $Cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if ($null -eq $Cargo) {
        Write-Host "ERROR: bhistorian.exe not built and cargo not found. Run: cargo build --manifest-path bhistorian/Cargo.toml --bin bhistorian"
        exit 3
    }
    Write-Host "Building bhistorian CLI..."
    & cargo build --manifest-path (Join-Path $RepoRoot "bhistorian\Cargo.toml") --bin bhistorian
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $Exe = Join-Path $RepoRoot "bhistorian\target\debug\bhistorian.exe"
}
Write-Host "Using CLI: $Exe"

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $Base = [System.IO.Path]::GetFileNameWithoutExtension($InputPath.TrimEnd('\'))
    $Stamp = Get-Date -Format "yyyyMMdd-HHmmss"
    $OutDir = Join-Path $RepoRoot "target\user-reports\$Base-$Stamp"
}
$CaseDir = Join-Path $OutDir "case"
$HtmlDir = Join-Path $OutDir "html"
[System.IO.Directory]::CreateDirectory($OutDir) | Out-Null

# ---------------- Optional vendor probe & convert (degrades cleanly, never blocks report) ----------------
$VendorSidecar = $null
if (-not $NoVendor) {
    $VendorExe = $null
    $exeDir = Split-Path -Parent $Exe
    $vcCandidates = @(
        (Join-Path $exeDir "bh-vendor-convert.exe"),
        (Join-Path $RepoRoot "bhistorian\target\debug\bh-vendor-convert.exe"),
        (Join-Path $RepoRoot "bhistorian\target\release\bh-vendor-convert.exe")
    ) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) -and (Test-Path -LiteralPath $_) }
    if ($vcCandidates.Count -gt 0) {
        $VendorExe = ($vcCandidates | ForEach-Object { Get-Item -LiteralPath $_ } | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
    } else {
        $Cargo = Get-Command cargo -ErrorAction SilentlyContinue
        if ($null -ne $Cargo) {
            Write-Host "Building bh-vendor-convert (for vendor probe/convert)..."
            & cargo build --manifest-path (Join-Path $RepoRoot "bhistorian\Cargo.toml") --bin bh-vendor-convert
            $BuiltVc = Join-Path $RepoRoot "bhistorian\target\debug\bh-vendor-convert.exe"
            if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $BuiltVc)) { $VendorExe = $BuiltVc }
        }
    }
    if ([string]::IsNullOrWhiteSpace($VendorExe)) {
        Write-Host "bh-vendor-convert.exe not found; skipping vendor conversion (report still generated; -NoVendor disables probing)."
    } else {
        Write-Host "[vendor] probe input"
        $probeStdout = Join-Path $OutDir "vendor-probe.json"
        $probeStderr = Join-Path $OutDir "vendor-probe.err.txt"
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        $ProbeRc = Invoke-NativeRaw -FilePath $VendorExe -Arguments @("probe", $InputPath) -StdoutPath $probeStdout -StderrPath $probeStderr
        $ErrorActionPreference = $prevEap
        $MatchedFamily = $false
        if ($ProbeRc -eq 0 -and (Test-Path -LiteralPath $probeStdout)) {
            try {
                $pj = [System.IO.File]::ReadAllText($probeStdout, [System.Text.Encoding]::UTF8) | ConvertFrom-Json
                if ($null -ne $pj.families) {
                    $hit = @($pj.families | Where-Object { $_.status -eq "matched" })
                    if ($hit.Count -gt 0) { $MatchedFamily = $true }
                }
            } catch {
                Write-Host "Note: vendor probe stdout JSON parse failed; skipping vendor conversion."
            }
        }
        if (-not $MatchedFamily) {
            Write-Host "No vendor family matched; skipping vendor conversion."
        } else {
            $props = Get-BugreportTimezoneAndDevice -Path $InputPath
            $TzToUse = $Timezone.Trim()
            if ([string]::IsNullOrWhiteSpace($TzToUse)) { $TzToUse = [string]$props[0] }
            $DevName = [string]$props[1]
            $OriginToUse = $SampleOrigin.Trim()
            if ([string]::IsNullOrWhiteSpace($OriginToUse)) {
                if (-not [string]::IsNullOrWhiteSpace($DevName)) {
                    $OriginToUse = ($DevName -replace '\s', '_')
                } else {
                    $OriginToUse = "user-supplied"
                }
            }
            if ($OriginToUse -match '\s') { $OriginToUse = $OriginToUse -replace '\s', '_' }

            $SidecarOut = Join-Path $OutDir "vendor-extension.json"
            $ConvertReportOut = Join-Path $OutDir "convert-report.json"
            $ConvertStdoutLog = Join-Path $OutDir "vendor-convert.out.json"
            $ConvertStderrLog = Join-Path $OutDir "vendor-convert.err.txt"
            $convArgs = @("convert", $InputPath, "--out", $SidecarOut, "--report", $ConvertReportOut, "--sample-origin", $OriginToUse)
            $canRunConvert = $true
            if (-not [string]::IsNullOrWhiteSpace($TzToUse)) {
                if ($TzToUse -notmatch '^[A-Za-z][A-Za-z0-9_+\-]*(/[A-Za-z0-9_+\-]+)*$') {
                    Write-Host "Warning: timezone '$TzToUse' is not IANA-shaped; skipping vendor conversion (pass -Timezone explicitly, e.g. Asia/Shanghai)."
                    $canRunConvert = $false
                } else {
                    $convArgs += @("--timezone", $TzToUse)
                }
            } else {
                Write-Host "Warning: persist.sys.timezone not found and -Timezone not set. Trying convert without --timezone (local-time sources require --timezone inside converter; on refusal we skip vendor cleanly)."
            }
            if ($canRunConvert) {
                Write-Host "[vendor] convert"
                $ErrorActionPreference = "Continue"
                $ConvRc = Invoke-NativeRaw -FilePath $VendorExe -Arguments $convArgs -StdoutPath $ConvertStdoutLog -StderrPath $ConvertStderrLog
                $ErrorActionPreference = $prevEap
                if ($ConvRc -eq 0 -and (Test-Path -LiteralPath $SidecarOut)) {
                    $VendorSidecar = $SidecarOut
                    Write-Host "Vendor conversion OK -> sidecar written"
                } else {
                    $errTail = ""
                    if (Test-Path -LiteralPath $ConvertStderrLog) {
                        $errTxt = [System.IO.File]::ReadAllText($ConvertStderrLog, [System.Text.Encoding]::UTF8)
                        if ($errTxt) { $errTail = $errTxt.Trim() }
                    }
                    if ($errTail.Length -gt 300) { $errTail = $errTail.Substring(0, 300) }
                    Write-Host "Note: vendor convert did not produce a sidecar (exit $ConvRc; $errTail). Report continues without vendor tab (retry with -Timezone if needed)."
                }
            }
        }
    }
}

Write-Host "[1/2] analyze -> $CaseDir"
$AnalyzeArgs = @("analyze", "--input", $AnalyzeInput, "--output", $CaseDir)
if ($null -ne $VendorSidecar) { $AnalyzeArgs += @("--vendor-extension", $VendorSidecar) }
& $Exe @AnalyzeArgs
$AnalyzeRc = $LASTEXITCODE
if (-not (Test-Path -LiteralPath (Join-Path $CaseDir "records.jsonl")) -and $AnalyzeRc -ne 0) {
    Write-Host "ERROR: analyze failed (exit $AnalyzeRc). No usable case directory was produced."
    exit $AnalyzeRc
}

Write-Host "[2/2] export html -> $HtmlDir"
if ($LegacyUi) {
    $ExportArgs = @("export", "--case", $CaseDir, "--format", "html", "--out", $HtmlDir, "--history-input", $AnalyzeInput, "--job-pairs-input", $AnalyzeInput)
} else {
    # v2 automatic aggregation: pass a single --history-input source (single extract derives all read-time panels).
    $ExportArgs = @("export", "--case", $CaseDir, "--format", "html", "--out", $HtmlDir, "--ui-v2", "--history-input", $AnalyzeInput)
    if ($ResolvedExtraSnapshots.Count -gt 0) {
        $ExportArgs += @("--power-snapshot", $AnalyzeInput)
        foreach ($Snap in $ResolvedExtraSnapshots) {
            $ExportArgs += @("--power-snapshot", $Snap)
        }
    }
}
if (-not [string]::IsNullOrWhiteSpace($PowerMonitorPath)) {
    $ExportArgs += @("--power-monitor-input", $PowerMonitorPath)
}
if (-not [string]::IsNullOrWhiteSpace($KernelTracePath)) {
    $ExportArgs += @("--kernel-trace-input", $KernelTracePath, "--kernel-device", $KernelDevice)
}
& $Exe @ExportArgs
if ($LASTEXITCODE -ne 0) {
    Write-Host "ERROR: export failed (exit $LASTEXITCODE)"
    exit $LASTEXITCODE
}

$Report = Join-Path $HtmlDir "report.html"
Write-Host "Report ready: $Report"
if ($Open -and -not $NoOpen) { Start-Process $Report }
