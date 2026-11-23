<#
.SYNOPSIS
  DuskTerm Phase 0 Windows benchmark. Run from the extracted bundle folder.
.DESCRIPTION
  Builds the GPUI spikes, then compares them with Alacritty and Tabby on this PC.
  Windows numbers are comparative only. The Office profile is an approximation.
  Tabby runs as an isolated instance and never touches your Tabby configuration.
#>
[CmdletBinding()]
param(
    [ValidateSet('Normal', 'Office')][string]$Profile = 'Normal',
    [string]$AlacrittyPath = '',
    [string]$TabbyPath = "$env:LOCALAPPDATA\Programs\Tabby\Tabby.exe",
    [ValidateRange(1, 100)][int]$Runs = 10,
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$Root = $PSScriptRoot
$Work = Join-Path $env:TEMP "duskterm-phase0-$PID"
New-Item -ItemType Directory -Force -Path $Work | Out-Null
$SpikeDir = Join-Path $Root 'spikes\gui-gpui'
$Spike = Join-Path $SpikeDir 'target\release\spike-gpui.exe'
$Idle = 'ping -n 600 127.0.0.1 >nul'

function Get-Median([double[]]$Values) {
    $sorted = @($Values | Sort-Object)
    $mid = [int][math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2) { return $sorted[$mid] }
    return ($sorted[$mid - 1] + $sorted[$mid]) / 2
}

function Stop-Tree([int]$Id) {
    & taskkill.exe /T /F /PID $Id 2>&1 | Out-Null
}

function Get-GpuMiB([int]$Id) {
    try {
        $samples = (Get-Counter "\GPU Process Memory(pid_${Id}_*)\Local Usage", "\GPU Process Memory(pid_${Id}_*)\Non Local Usage" -ErrorAction Stop).CounterSamples
        return [math]::Round((($samples | Measure-Object CookedValue -Sum).Sum) / 1MB, 1)
    } catch { return $null }
}

function Measure-Target([string]$Name, [scriptblock]$Launch, [string]$ReadyPattern) {
    $starts = @(); $private = @(); $working = @(); $gpu = @(); $warp = @()
    for ($run = 1; $run -le $Runs; $run++) {
        $ready = Join-Path $Work "$Name-$run.ready"
        Remove-Item $ready -ErrorAction SilentlyContinue
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $process = & $Launch $ready
        try {
            while (-not ((Test-Path $ready) -and (Select-String -Path $ready -Pattern $ReadyPattern -Quiet))) {
                if ($process.HasExited) { throw "$Name exited before ready (run $run)" }
                if ($clock.Elapsed.TotalSeconds -gt 45) { throw "$Name not ready within 45 s (run $run)" }
                Start-Sleep -Milliseconds 2
            }
            $starts += $clock.Elapsed.TotalMilliseconds
            Start-Sleep -Seconds 2
            $process.Refresh()
            if ($process.HasExited) { throw "$Name exited while settling (run $run)" }
            $private += $process.PrivateMemorySize64 / 1MB
            $working += $process.WorkingSet64 / 1MB
            $sample = Get-GpuMiB $process.Id
            if ($null -ne $sample) { $gpu += $sample }
            $warp += [bool]($process.Modules | Where-Object { $_.ModuleName -ieq 'd3d10warp.dll' })
        } finally {
            Stop-Tree $process.Id
        }
    }
    $warpRuns = @($warp | Where-Object { $_ }).Count
    [ordered]@{
        runs = $Runs
        startup_ms_median = [math]::Round((Get-Median $starts), 1)
        private_mib_median = [math]::Round((Get-Median $private), 1)
        working_set_mib_median = [math]::Round((Get-Median $working), 1)
        gpu_mib_median = if ($gpu.Count) { Get-Median $gpu } else { $null }
        warp_loaded_runs = $warpRuns
    }
}

if (-not $SkipBuild) {
    Push-Location $SpikeDir
    try {
        & cargo build --release --locked --bins
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    } finally { Pop-Location }
}
if (-not (Test-Path $Spike)) { throw "Spike not found: $Spike" }

$self = [Diagnostics.Process]::GetCurrentProcess()
$originalAffinity = $self.ProcessorAffinity
$results = [ordered]@{
    evidence = if ($Profile -eq 'Office') { 'approximated' } else { 'measured, ratios only' }
    profile = $Profile
    cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
    gpu = @(Get-CimInstance Win32_VideoController | ForEach-Object Name)
    windows = (Get-CimInstance Win32_OperatingSystem).Version
    targets = [ordered]@{}
}
try {
    if ($Profile -eq 'Office') {
        if ([Environment]::ProcessorCount -lt 4) { throw 'Office profile needs at least 4 logical processors.' }
        $self.ProcessorAffinity = [IntPtr]0xF
    }
    $results.targets.gpui = Measure-Target 'gpui' {
        param($ready)
        $env:DT_PROBE_FILE = $ready
        $env:DT_SPIKE_CMD = "echo $ & $Idle"
        try { Start-Process -FilePath $Spike -PassThru } finally {
            Remove-Item Env:DT_PROBE_FILE, Env:DT_SPIKE_CMD
        }
    } '"ready"'
    if ($AlacrittyPath -and (Test-Path $AlacrittyPath)) {
        $results.targets.alacritty = Measure-Target 'alacritty' {
            param($ready)
            Start-Process -FilePath $AlacrittyPath -PassThru -ArgumentList @('-e', 'cmd.exe', '/C', "echo ready>`"$ready`" & $Idle")
        } 'ready'
    }
    if (Test-Path $TabbyPath) {
        $tabbyData = Join-Path $Work 'tabby-profile'
        $results.targets.tabby = Measure-Target 'tabby' {
            param($ready)
            $launcher = Join-Path $Work 'tabby-ready.cmd'
            Set-Content -Path $launcher -Encoding ascii -Value "@echo ready>`"$ready`"`r`n@$Idle"
            $env:TABBY_CONFIG_DIRECTORY = $tabbyData
            try {
                Start-Process -FilePath $TabbyPath -PassThru -ArgumentList @("--user-data-dir=`"$tabbyData`"", 'run', "`"$launcher`"")
            } finally { Remove-Item Env:TABBY_CONFIG_DIRECTORY }
        } 'ready'
    }
} finally {
    $self.ProcessorAffinity = $originalAffinity
}
if ($Profile -eq 'Office' -and $results.targets.gpui.warp_loaded_runs -ne $Runs) {
    $results.evidence = 'invalid: WARP was not active in every run. See windows-checklist.md'
}
$output = Join-Path $Root "results-windows-$($Profile.ToLower()).json"
$results | ConvertTo-Json -Depth 5 | Set-Content -Path $output -Encoding utf8
Remove-Item $Work -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "Results written to $output"
