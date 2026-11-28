<#
.SYNOPSIS
  DuskTerm Windows benchmark kit. Run it from the extracted kit folder.
.DESCRIPTION
  Starts the instrumented DuskTerm build (feature bench-telemetry) in an isolated
  configuration folder, drives it through the levels Low, Medium, High and Extreme, and writes
  one result file per machine: results\duskterm-bench-<machine>-<date>.json plus a readable
  .txt summary. Your own DuskTerm configuration is never read or changed.

  The result holds no personal data: no user name, host name or path. The machine label is
  the -Machine value you choose. Paths and names that still reach a log line are replaced by
  placeholders before the file is written.

  Works with Windows PowerShell 5.1 and PowerShell 7.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\run.ps1 -Machine office
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\run.ps1 -Machine laptop -Levels Low,Medium
#>
[CmdletBinding()]
param(
    # Label for this machine in the file name and the result, such as office or laptop.
    [Parameter(Mandatory = $true)][ValidatePattern('^[A-Za-z0-9_-]{1,32}$')][string]$Machine,
    # Low, Medium, High, Extreme. `-Levels Low,Medium` also works through `powershell -File`,
    # which passes one string: every item is split on commas and checked below.
    [string[]]$Levels = @('Low', 'Medium', 'High', 'Extreme'),
    [string]$Exe = '',
    # Launches for the startup measurement; the first one is the cold start.
    [ValidateRange(2, 50)][int]$StartupRuns = 6,
    [ValidateRange(10, 600)][int]$ReadyTimeoutSec = 60,
    [ValidateRange(30, 7200)][int]$StepTimeoutSec = 900,
    # Skips the per-module memory pass, which takes about 4 s per module and level.
    [switch]$SkipModules,
    # Which ConPTY the app uses. auto: a conpty.dll next to duskterm.exe when the kit ships one
    # (the OpenConsole kit), else the system one. system: always the system ConPTY
    # (DUSKTERM_CONPTY=system), to compare both on the same machine with the OpenConsole kit.
    [ValidateSet('auto', 'system')][string]$ConPty = 'auto',
    # Linux/CI check of the script logic and the result schema: drives fake-duskterm.ps1 instead
    # of DuskTerm, with tiny data files and short waits. Its result is marked as a dry run.
    [switch]$DryRun
)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$SchemaVersion = 'duskterm-bench/1'
$Root = $PSScriptRoot
$OnWindows = ($PSVersionTable.PSEdition -eq 'Desktop') -or ((Test-Path variable:IsWindows) -and $IsWindows)
$Utf8 = New-Object System.Text.UTF8Encoding($false)
$Clock = [Diagnostics.Stopwatch]::StartNew()
$Scale = if ($DryRun) { 0.05 } else { 1.0 }
$KnownLevels = @('Low', 'Medium', 'High', 'Extreme')
$Levels = @(foreach ($item in $Levels) {
        foreach ($part in ($item -split ',')) {
            $part = $part.Trim()
            if (-not $part) { continue }
            $match = @($KnownLevels | Where-Object { $_ -eq $part })
            if (-not $match) { throw "Unknown level '$part'. Use Low, Medium, High or Extreme." }
            $match[0]
        }
    })
if (-not $Levels) { throw 'No level given. Use Low, Medium, High or Extreme.' }

# Level definitions (owner, 2026-11-25). Sizes in MB; repeats give min/median/p95.
$LevelTable = [ordered]@{
    Low     = @{ tabs = 1; splits = 1; cat_mb = 10; cat_repeats = 3; cat_parallel = 1; commands = 100; scrollback = 10000; resizes = 20 }
    Medium  = @{ tabs = 5; splits = 2; cat_mb = 100; cat_repeats = 3; cat_parallel = 1; commands = 300; scrollback = 50000; resizes = 50 }
    High    = @{ tabs = 20; splits = 4; cat_mb = 500; cat_repeats = 2; cat_parallel = 1; commands = 1000; scrollback = 100000; resizes = 100 }
    Extreme = @{ tabs = 50; splits = 8; cat_mb = 500; cat_repeats = 1; cat_parallel = 4; commands = 2000; scrollback = 200000; resizes = 200 }
}

# ---------------------------------------------------------------- privacy

$Secrets = New-Object System.Collections.Generic.List[object]
function Add-Secret([string]$Value, [string]$Placeholder) {
    if ($Value -and $Value.Length -ge 3) { $Secrets.Add(@($Value, $Placeholder)) }
}
foreach ($pair in @(
        @($env:USERPROFILE, '<home>'), @($env:LOCALAPPDATA, '<localappdata>'), @($env:APPDATA, '<appdata>'),
        @($env:TEMP, '<temp>'), @($env:HOME, '<home>'), @($Root, '<kit>'), @($env:USERNAME, '<user>'),
        @($env:USER, '<user>'), @($env:COMPUTERNAME, '<host>'), @($env:USERDOMAIN, '<domain>'), @($env:USERDNSDOMAIN, '<dnsdomain>'),
        @($env:LOGONSERVER, '<server>'), @([Environment]::MachineName, '<host>'), @([Environment]::UserName, '<user>'))) {
    Add-Secret $pair[0] $pair[1]
}
# Longest first, so a home path is replaced before the user name inside it.
$SecretList = @($Secrets | Sort-Object { $_[0].Length } -Descending)

function Protect-Text([string]$Text) {
    if (-not $Text) { return $Text }
    foreach ($secret in $SecretList) {
        foreach ($form in @($secret[0], $secret[0].Replace('\', '\\'), $secret[0].Replace('\', '/'))) {
            $Text = [regex]::Replace($Text, [regex]::Escape($form), $secret[1], 'IgnoreCase')
        }
    }
    return $Text
}

# ---------------------------------------------------------------- helpers

$Failures = New-Object System.Collections.Generic.List[object]
function Add-Failure([string]$Level, [string]$Phase, [string]$Message) {
    $Failures.Add([ordered]@{ level = $Level; phase = $Phase; message = (Protect-Text $Message) })
    Write-Warning "[$Level/$Phase] $Message"
}

# Values stay objects until the missing ones are dropped: a [double[]] parameter would turn a
# null (a counter that gave nothing, such as GPU % without counters) into 0 and skew min and median.
function Get-Stats([object[]]$Values) {
    $sorted = @($Values | Where-Object { $null -ne $_ -and "$_" -ne '' } | ForEach-Object { [double]$_ } | Sort-Object)
    $n = $sorted.Count
    if ($n -eq 0) { return $null }
    $mid = [int][math]::Floor($n / 2)
    $median = if ($n % 2) { $sorted[$mid] } else { ($sorted[$mid - 1] + $sorted[$mid]) / 2 }
    $rank = [math]::Max(0, [int][math]::Ceiling(0.95 * $n) - 1)
    [ordered]@{
        n = $n
        min = [math]::Round($sorted[0], 3)
        median = [math]::Round($median, 3)
        p95 = [math]::Round($sorted[$rank], 3)
        max = [math]::Round($sorted[$n - 1], 3)
    }
}

function New-Measure([string]$Unit, [object[]]$Values) {
    $stats = Get-Stats $Values
    $entry = [ordered]@{ unit = $Unit }
    if ($null -eq $stats) { $entry.n = 0; return $entry }
    foreach ($key in $stats.Keys) { $entry[$key] = $stats[$key] }
    return $entry
}

function Read-Shared([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return '' }
    $stream = [IO.File]::Open($Path, 'Open', 'Read', 'ReadWrite, Delete')
    try { return (New-Object IO.StreamReader($stream, $Utf8)).ReadToEnd() } finally { $stream.Dispose() }
}

function Get-Field($Object, [string]$Name) {
    if ($null -eq $Object) { return $null }
    $property = $Object.PSObject.Properties[$Name]
    if ($property) { return $property.Value }
    return $null
}

function Get-MiB([double]$Bytes) { [math]::Round($Bytes / 1MB, 2) }

# ---------------------------------------------------------------- machine load

# Sampled in a background runspace, so CIM queries (the GPU engine counters can take over a
# second) never block a timed phase. The runspace's CPU is part of the harness CPU reported.
$script:CurrentLevel = 'setup'
$LoadShared = [hashtable]::Synchronized(@{ Level = 'setup'; Stop = $false; Samples = [System.Collections.ArrayList]::Synchronized((New-Object System.Collections.ArrayList)); QueryMs = [System.Collections.ArrayList]::Synchronized((New-Object System.Collections.ArrayList)) })
$LoadSampler = {
    param($Shared, [bool]$OnWindows)
    $ErrorActionPreference = 'SilentlyContinue'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $tick = 0
    while (-not $Shared.Stop) {
        $began = $clock.ElapsedMilliseconds
        $sample = [ordered]@{ level = $Shared.Level; t_ms = $began; cpu_percent = $null; ram_used_percent = $null; gpu_percent = $null }
        if ($OnWindows) {
            try {
                $cpu = Get-CimInstance -ClassName Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'" -ErrorAction Stop
                $sample.cpu_percent = [double]$cpu.PercentProcessorTime
            } catch { }
            try {
                $os = Get-CimInstance -ClassName Win32_OperatingSystem -ErrorAction Stop
                $sample.ram_used_percent = [math]::Round(100 * (1 - $os.FreePhysicalMemory / $os.TotalVisibleMemorySize), 1)
            } catch { }
            # The GPU engine class has hundreds of instances: read it every 5 s only. Class
            # names are not localized, unlike Get-Counter paths on an Italian Windows.
            if ($tick % 5 -eq 0) {
                try {
                    $engines = Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction Stop |
                        Where-Object { $_.Name -like '*engtype_3D*' }
                    $sum = ($engines | Measure-Object -Property UtilizationPercentage -Sum).Sum
                    if ($null -ne $sum) { $sample.gpu_percent = [math]::Min(100, [double]$sum) }
                } catch { }
            }
        } else {
            try {
                $load = ([IO.File]::ReadAllText('/proc/loadavg')) -split ' '
                $sample.cpu_percent = [math]::Round(100 * [double]$load[0] / [Environment]::ProcessorCount, 1)
                $mem = [IO.File]::ReadAllLines('/proc/meminfo')
                $total = [double](($mem | Where-Object { $_ -like 'MemTotal:*' }) -replace '\D', '')
                $avail = [double](($mem | Where-Object { $_ -like 'MemAvailable:*' }) -replace '\D', '')
                $sample.ram_used_percent = [math]::Round(100 * (1 - $avail / $total), 1)
            } catch { }
        }
        [void]$Shared.Samples.Add($sample)
        [void]$Shared.QueryMs.Add([double]($clock.ElapsedMilliseconds - $began))
        $tick++
        $wait = 1000 - ($clock.ElapsedMilliseconds - $began)
        while ($wait -gt 0 -and -not $Shared.Stop) { Start-Sleep -Milliseconds ([math]::Min(100, $wait)); $wait -= 100 }
    }
}
$script:Sampler = $null
function Start-LoadSampler {
    $runspace = [runspacefactory]::CreateRunspace()
    $runspace.Open()
    $shell = [powershell]::Create()
    $shell.Runspace = $runspace
    [void]$shell.AddScript($LoadSampler).AddArgument($LoadShared).AddArgument($OnWindows)
    $script:Sampler = @{ Shell = $shell; Runspace = $runspace; Handle = $shell.BeginInvoke() }
}
function Stop-LoadSampler {
    if (-not $script:Sampler) { return }
    $LoadShared.Stop = $true
    try {
        if ($script:Sampler.Handle.AsyncWaitHandle.WaitOne(10000)) { [void]$script:Sampler.Shell.EndInvoke($script:Sampler.Handle) }
        else { $script:Sampler.Shell.Stop() }
    } catch { }
    $script:Sampler.Shell.Dispose()
    $script:Sampler.Runspace.Dispose()
    $script:Sampler = $null
}
function Set-Level([string]$Name) { $script:CurrentLevel = $Name; $LoadShared.Level = $Name }

function Wait-Until([scriptblock]$Condition, [int]$TimeoutSec, [string]$What, $Session = $null) {
    $deadline = $Clock.ElapsedMilliseconds + 1000 * $TimeoutSec
    while (-not (& $Condition)) {
        if ($Session -and $Session.Process.HasExited) { throw "DuskTerm exited while waiting for $What" }
        if ($Clock.ElapsedMilliseconds -gt $deadline) { throw "timed out after $TimeoutSec s waiting for $What" }
        Start-Sleep -Milliseconds 20
    }
}

function Wait-Settle([double]$Seconds) {
    Start-Sleep -Milliseconds ([int](1000 * $Seconds * $Scale))
}

# ---------------------------------------------------------------- system information

function Get-SystemInfo {
    $info = [ordered]@{ os = $null; cpu = $null; ram_bytes = $null; gpus = @(); power = $null; powershell = $PSVersionTable.PSVersion.ToString() }
    if (-not $OnWindows) {
        $info.os = [ordered]@{ caption = 'dry run on ' + [Environment]::OSVersion.Platform; version = [Environment]::OSVersion.Version.ToString(); build = $null; architecture = [Environment]::Is64BitOperatingSystem }
        $info.cpu = [ordered]@{ name = 'dry run'; cores = $null; logical = [Environment]::ProcessorCount; max_mhz = $null }
        return $info
    }
    try {
        $os = Get-CimInstance Win32_OperatingSystem
        $info.os = [ordered]@{ caption = $os.Caption; version = $os.Version; build = $os.BuildNumber; architecture = $os.OSArchitecture }
        $info.ram_bytes = [int64]$os.TotalVisibleMemorySize * 1024
    } catch { Add-Failure 'setup' 'system' "Win32_OperatingSystem: $_" }
    try {
        $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
        $info.cpu = [ordered]@{ name = $cpu.Name.Trim(); cores = $cpu.NumberOfCores; logical = $cpu.NumberOfLogicalProcessors; max_mhz = $cpu.MaxClockSpeed }
    } catch { Add-Failure 'setup' 'system' "Win32_Processor: $_" }
    try {
        $info.gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object {
                [ordered]@{
                    name = $_.Name; driver_version = $_.DriverVersion; adapter_ram_bytes = $_.AdapterRAM
                    resolution = "$($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution)"; refresh_hz = $_.CurrentRefreshRate
                }
            })
    } catch { Add-Failure 'setup' 'system' "Win32_VideoController: $_" }
    try {
        $battery = Get-CimInstance Win32_Battery | Select-Object -First 1
        $info.power = if ($battery) { if ($battery.BatteryStatus -eq 2) { 'battery present, on AC' } else { 'battery present, on battery' } } else { 'no battery' }
    } catch { }
    return $info
}

function Get-BuildInfo([string]$Path) {
    $build = [ordered]@{ variant = 'unknown'; target = $null; profile = $null; features = $null; commit = $null; size_bytes = $null; sha256 = $null }
    $file = Join-Path $Root 'build-info.json'
    if (Test-Path $file) {
        try {
            $json = Get-Content -Raw $file | ConvertFrom-Json
            foreach ($key in @('variant', 'target', 'profile', 'features', 'commit')) { $build[$key] = Get-Field $json $key }
        } catch { Add-Failure 'setup' 'build-info' "$_" }
    }
    if (Test-Path -LiteralPath $Path) {
        $build.size_bytes = (Get-Item -LiteralPath $Path).Length
        $build.sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLower()
    }
    if ($DryRun) { $build.variant = 'dry-run (fake-duskterm.ps1)' }
    return $build
}

# ---------------------------------------------------------------- sessions

$Work = Join-Path ([IO.Path]::GetTempPath()) "duskterm-bench-$PID"
$DataDir = Join-Path $Work 'data'
$ConfigDir = Join-Path $Work 'config'
New-Item -ItemType Directory -Force -Path $Work, $DataDir, $ConfigDir | Out-Null
# Isolated settings: no welcome tab, no restored tabs; everything else at its default.
[IO.File]::WriteAllText((Join-Path $ConfigDir 'config.toml'), "version = 1`n[general]`nenable_welcome_tab = false`nrecover_tabs = false`n", $Utf8)

if (-not $Exe) {
    $Exe = if ($DryRun) { Join-Path (Join-Path $Root 'dryrun') 'fake-duskterm.ps1' } else { Join-Path $Root 'duskterm.exe' }
}
if (-not (Test-Path -LiteralPath $Exe)) { throw "DuskTerm not found: $Exe. Run from the extracted kit folder or pass -Exe." }

function Start-Session([string]$Name, [switch]$ProbeOnly) {
    $dir = Join-Path $Work $Name
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $session = @{
        Name = $Name; Dir = $dir; Seq = 0
        Telemetry = Join-Path $dir 'telemetry.jsonl'; Driver = Join-Path $dir 'driver.txt'
        Probe = Join-Path $dir 'probe.jsonl'; Err = Join-Path $dir 'stderr.txt'; Out = Join-Path $dir 'stdout.txt'
        Phases = Join-Path $dir 'phases.jsonl'; LaunchUtc = $null
        Process = $null; StartupMs = $null; ProbeOnly = [bool]$ProbeOnly
        # Telemetry is read incrementally: bytes already parsed are never read again.
        TelOffset = [int64]0; TelEvents = (New-Object System.Collections.Generic.List[object]); Acks = @{}; Checked = 0
        Lines = (New-Object System.Collections.Generic.List[string])
    }
    [IO.File]::WriteAllText($session.Driver, '', $Utf8)
    $vars = @{
        DT_PROBE_FILE = $session.Probe; DT_PROBE_PHASES = $session.Phases; DT_PROBE_WINDOW = '1280x800'; DUSKTERM_CONFIG_DIR = $ConfigDir
        DT_BENCH_DATA = $DataDir; DUSKTERM_LOG = 'warn'; DUSKTERM_NO_SHELL_INTEGRATION = '1'
        # Only read by duskterm-hotpath.exe: no metrics server (no port opened), JSON report.
        HOTPATH_METRICS_SERVER_OFF = '1'; HOTPATH_OUTPUT_FORMAT = 'json'; HOTPATH_OUTPUT_PATH = (Join-Path $dir 'hotpath.json')
    }
    if (-not $ProbeOnly) {
        $vars.DT_TELEMETRY_FILE = $session.Telemetry
        $vars.DT_BENCH_DRIVER = $session.Driver
        $vars.DT_TELEMETRY_INTERVAL_MS = '250'
    }
    foreach ($key in $vars.Keys) { [Environment]::SetEnvironmentVariable($key, $vars[$key], 'Process') }
    $session.LaunchUtc = [DateTime]::UtcNow
    $watch = [Diagnostics.Stopwatch]::StartNew()
    try {
        if ($DryRun) {
            $shell = (Get-Process -Id $PID).Path
            $session.Process = Start-Process -FilePath $shell -PassThru -ArgumentList @('-NoProfile', '-File', $Exe) `
                -RedirectStandardError $session.Err -RedirectStandardOutput $session.Out
        } else {
            $session.Process = Start-Process -FilePath $Exe -PassThru -WorkingDirectory $DataDir `
                -RedirectStandardError $session.Err -RedirectStandardOutput $session.Out
        }
    } finally {
        foreach ($key in $vars.Keys) { [Environment]::SetEnvironmentVariable($key, $null, 'Process') }
    }
    $probe = $session.Probe
    Wait-Until { (Read-Shared $probe).Contains('"event":"ready"') } $ReadyTimeoutSec 'the first prompt' $session
    $session.StartupMs = $watch.Elapsed.TotalMilliseconds
    return $session
}

# Never throws: it runs from `finally` blocks, and a failure here must not lose the result.
function Stop-Session($Session) {
    if (-not $Session -or -not $Session.Process) { return }
    $ErrorActionPreference = 'SilentlyContinue'
    try {
        # A startup session has no driver: nobody would read `quit`, so it is killed at once.
        if (-not $Session.ProbeOnly -and -not $Session.Process.HasExited) {
            Send-Driver $Session @('quit') | Out-Null
            $Session.Process.WaitForExit(10000) | Out-Null
        }
    } catch { }
    try {
        if (-not $Session.Process.HasExited) {
            # taskkill /T also ends the shells and console hosts of every tab. Its stderr is
            # discarded through cmd.exe so Windows PowerShell 5.1 never sees it as an error.
            if ($OnWindows) { & cmd.exe /d /c "taskkill /T /F /PID $($Session.Process.Id) >nul 2>&1" | Out-Null }
            else { Stop-Process -Id $Session.Process.Id -Force -ErrorAction SilentlyContinue }
            $Session.Process.WaitForExit(5000) | Out-Null
        }
    } catch { }
}

# Appends driver commands; returns the sequence number of the last one.
function Send-Driver($Session, [string[]]$Lines) {
    [IO.File]::AppendAllText($Session.Driver, (($Lines -join "`n") + "`n"), $Utf8)
    foreach ($line in $Lines) { $Session.Lines.Add($line) }
    $Session.Seq += $Lines.Count
    return $Session.Seq
}

# Parses the telemetry lines written since the last call. Only complete lines are consumed.
function Update-Telemetry($Session) {
    if (-not (Test-Path -LiteralPath $Session.Telemetry)) { return }
    $stream = [IO.File]::Open($Session.Telemetry, 'Open', 'Read', 'ReadWrite, Delete')
    try {
        $length = $stream.Length - $Session.TelOffset
        if ($length -le 0) { return }
        $bytes = New-Object byte[] $length
        [void]$stream.Seek($Session.TelOffset, 'Begin')
        $read = $stream.Read($bytes, 0, $length)
    } finally { $stream.Dispose() }
    $end = [Array]::LastIndexOf($bytes, [byte]10, $read - 1)
    if ($end -lt 0) { return }
    $Session.TelOffset += $end + 1
    foreach ($line in ($Utf8.GetString($bytes, 0, $end + 1) -split "`n")) {
        $line = $line.Trim()
        if (-not $line) { continue }
        try { $event = $line | ConvertFrom-Json } catch { continue }
        $Session.TelEvents.Add($event)
        if ((Get-Field $event 'event') -eq 'ack') { $Session.Acks[[int](Get-Field $event 'n')] = [bool](Get-Field $event 'ok') }
    }
}

# Waits for the ack of driver command $Sequence; a command the app refused (ok: false) fails.
function Wait-Ack($Session, [int]$Sequence, [int]$TimeoutSec = $StepTimeoutSec) {
    $acks = $Session.Acks
    Wait-Until { Update-Telemetry $Session; $acks.ContainsKey($Sequence) } $TimeoutSec "driver command $Sequence" $Session
    # Acks arrive in order, so every command up to $Sequence is answered now.
    for ($n = $Session.Checked + 1; $n -le $Sequence; $n++) {
        $Session.Checked = $n
        if ($acks.ContainsKey($n) -and -not $acks[$n]) {
            $words = @($Session.Lines[$n - 1] -split ' ')
            # The verb, plus the action or module id; never typed text, which may hold paths.
            $what = if ($words[0] -in @('action', 'module') -and $words.Count -gt 1) { "$($words[0]) $($words[1])" } else { $words[0] }
            throw "DuskTerm refused driver command $n ($what)"
        }
    }
}

function Invoke-Driver($Session, [string[]]$Lines, [int]$TimeoutSec = $StepTimeoutSec) {
    $last = Send-Driver $Session $Lines
    Wait-Ack $Session $last $TimeoutSec
    return $last
}

function Set-Mark($Session, [string]$Name) { Invoke-Driver $Session @("mark $Name") 60 | Out-Null }

# Memory of DuskTerm alone and of its process tree (shells and conhost per tab included).
function Get-AppMemory($Session) {
    $result = [ordered]@{ private_bytes = $null; working_set_bytes = $null; tree_private_bytes = $null; tree_working_set_bytes = $null; cpu_ms = $null; processes = 1 }
    $process = Get-Process -Id $Session.Process.Id -ErrorAction SilentlyContinue
    if (-not $process) { return $result }
    $result.private_bytes = $process.PrivateMemorySize64
    $result.working_set_bytes = $process.WorkingSet64
    $result.cpu_ms = [math]::Round($process.TotalProcessorTime.TotalMilliseconds, 1)
    $result.tree_private_bytes = $process.PrivateMemorySize64
    $result.tree_working_set_bytes = $process.WorkingSet64
    if ($OnWindows) {
        try {
            $all = @(Get-CimInstance Win32_Process -Property Name, ProcessId, ParentProcessId, PrivatePageCount, WorkingSetSize)
            $ids = @{ [uint32]$Session.Process.Id = $true }
            do {
                $added = $false
                foreach ($row in $all) {
                    if ($ids.ContainsKey([uint32]$row.ParentProcessId) -and -not $ids.ContainsKey([uint32]$row.ProcessId)) {
                        $ids[[uint32]$row.ProcessId] = $true; $added = $true
                    }
                }
            } while ($added)
            $tree = @($all | Where-Object { $ids.ContainsKey([uint32]$_.ProcessId) })
            $result.tree_private_bytes = [int64]($tree | Measure-Object -Property PrivatePageCount -Sum).Sum
            $result.tree_working_set_bytes = [int64]($tree | Measure-Object -Property WorkingSetSize -Sum).Sum
            $result.processes = $tree.Count
            # The console hosts under DuskTerm: OpenConsole.exe proves the bundled ConPTY found
            # its host; conhost.exe is the system one (or the bundled DLL's fallback).
            foreach ($row in $tree) {
                if (@('OpenConsole.exe', 'conhost.exe') -contains $row.Name -and $script:ConPtyInfo.hosts -notcontains $row.Name) {
                    $script:ConPtyInfo.hosts += $row.Name
                }
            }
        } catch { }
    }
    return $result
}

# Process CPU over a quiet window, in percent of one core.
function Measure-IdleCpu($Session, [double]$Seconds) {
    $before = (Get-AppMemory $Session).cpu_ms
    $watch = [Diagnostics.Stopwatch]::StartNew()
    Wait-Settle $Seconds
    $after = (Get-AppMemory $Session).cpu_ms
    if ($null -eq $before -or $null -eq $after -or $watch.ElapsedMilliseconds -le 0) { return $null }
    return [math]::Round(100 * ($after - $before) / $watch.ElapsedMilliseconds, 2)
}

# ---------------------------------------------------------------- data files

function New-DataFile([int]$MegaBytes) {
    $path = Join-Path $DataDir "cat-$MegaBytes.txt"
    $bytes = [int64]([math]::Max(1, $MegaBytes * $Scale) * 1MB)
    if ((Test-Path $path) -and (Get-Item $path).Length -eq $bytes) { return $path }
    $line = $Utf8.GetBytes("DuskTerm benchmark line: the quick brown fox jumps over the lazy dog 0123456789 ABCDEFGHIJ`r`n")
    $block = New-Object byte[] (1MB)
    for ($i = 0; $i -lt $block.Length; $i++) { $block[$i] = $line[$i % $line.Length] }
    $stream = [IO.File]::Create($path)
    try { for ($written = 0; $written -lt $bytes; $written += $block.Length) { $stream.Write($block, 0, $block.Length) } }
    finally { $stream.Dispose() }
    return $path
}

function Test-DiskSpace([int64]$Needed) {
    try {
        $drive = New-Object IO.DriveInfo ([IO.Path]::GetPathRoot($DataDir))
        return $drive.AvailableFreeSpace -gt ($Needed + 200MB)
    } catch { return $true }
}

# ---------------------------------------------------------------- telemetry analysis

function Get-Telemetry($Session) {
    Update-Telemetry $Session
    $events = $Session.TelEvents
    $marks = @{}
    $acks = @{}
    $gpu = $null
    $start = $null
    $modules = @()
    foreach ($event in $events) {
        switch ((Get-Field $event 'event')) {
            'mark' { $marks[(Get-Field $event 'name')] = [double](Get-Field $event 't_ms') }
            'ack' { $acks[[int](Get-Field $event 'n')] = $event }
            'gpu' { $gpu = $event }
            'start' { if (-not $start) { $start = $event } }
            'modules' { $modules = @(Get-Field $event 'modules') }
        }
    }
    return @{ Events = $events; Marks = $marks; Acks = $acks; Gpu = $gpu; Modules = $modules; Start = $start }
}

# GPUI's DirectX device loss and swap chain counters from the last telemetry sample, or $null.
function Get-GpuCounters($Telemetry) {
    $samples = @($Telemetry.Events | Where-Object { (Get-Field $_ 'event') -eq 'sample' -and $null -ne (Get-Field $_ 'gpu_device_lost') })
    if (-not $samples.Count) { return $null }
    $last = $samples[-1]
    $counters = [ordered]@{}
    foreach ($name in @('device_lost', 'recovered', 'recovery_failed', 'swap_chain_recreated', 'resize_buffers', 'resizes_coalesced', 'frames_skipped')) {
        $counters[$name] = Get-Field $last "gpu_$name"
    }
    return $counters
}

# Records the adapter (the app's first `gpu` event) and the level's last GPU counters. Runs
# after every level too, so a level that crashes still says which adapter it drew with.
function Save-GpuState($Session, $Level) {
    if (-not $Session) { return }
    $t = Get-Telemetry $Session
    if ($t.Gpu -and -not $script:Renderer) {
        $script:Renderer = [ordered]@{
            device = Get-Field $t.Gpu 'device'; driver = Get-Field $t.Gpu 'driver'
            driver_info = Get-Field $t.Gpu 'driver_info'; software = Get-Field $t.Gpu 'software'
        }
    }
    Save-ConPty $t
    $counters = Get-GpuCounters $t
    if ($counters) { $Level.gpu_recovery = $counters }
}

# The ConPTY the app reported in its first `start` event: bundled (conpty.dll next to the
# executable) or system (kernel32).
function Save-ConPty($Telemetry) {
    if ($null -ne $script:ConPtyInfo.used -or -not $Telemetry.Start) { return }
    $script:ConPtyInfo.used = Get-Field $Telemetry.Start 'conpty'
}

# What the kit ships next to the executable: conpty.dll and OpenConsole.exe, with their file
# versions when Windows reports them. `hosts` collects the console host processes seen under
# DuskTerm during the run.
function Get-ConPtyFiles([string]$Dir) {
    $info = [ordered]@{ used = $null; requested = $ConPty; dll_present = $false; dll_version = $null; openconsole_present = $false; openconsole_version = $null; hosts = @() }
    foreach ($pair in @(@('dll', 'conpty.dll'), @('openconsole', 'OpenConsole.exe'))) {
        $path = Join-Path $Dir $pair[1]
        if (-not (Test-Path -LiteralPath $path)) { continue }
        $info["$($pair[0])_present"] = $true
        try {
            $version = (Get-Item -LiteralPath $path).VersionInfo.FileVersion
            if ($version) { $info["$($pair[0])_version"] = "$version".Trim() }
        } catch { }
    }
    return $info
}

# Paint times (ms) of the samples written between two marks.
function Get-PaintMs($Telemetry, [string]$From, [string]$To) {
    if (-not $Telemetry.Marks.ContainsKey($From)) { return @() }
    $start = $Telemetry.Marks[$From]
    $end = if ($To -and $Telemetry.Marks.ContainsKey($To)) { $Telemetry.Marks[$To] } else { [double]::MaxValue }
    $values = New-Object System.Collections.Generic.List[double]
    foreach ($event in $Telemetry.Events) {
        if ((Get-Field $event 'event') -ne 'sample') { continue }
        $t = [double](Get-Field $event 't_ms')
        if ($t -le $start -or $t -gt $end + 300) { continue }
        foreach ($us in @(Get-Field $event 'paint_us')) { if ($null -ne $us) { $values.Add([double]$us / 1000) } }
    }
    return , $values.ToArray()
}

# PTY output stages (the `pty` object of each sample) summed between two marks, with the wall
# time between them; $null when the build writes no stages.
function Get-PtyStages($Telemetry, [string]$From, [string]$To) {
    if (-not ($Telemetry.Marks.ContainsKey($From) -and $Telemetry.Marks.ContainsKey($To))) { return $null }
    $start = $Telemetry.Marks[$From]
    $end = $Telemetry.Marks[$To]
    $sum = [ordered]@{ wall_ms = $end - $start; bytes = 0.0; reads = 0.0; max_read = 0.0; wait_us = 0.0; sink_us = 0.0; lock_us = 0.0; parse_us = 0.0; sizes = @(0.0, 0.0, 0.0, 0.0, 0.0) }
    $seen = $false
    foreach ($event in $Telemetry.Events) {
        if ((Get-Field $event 'event') -ne 'sample') { continue }
        $t = [double](Get-Field $event 't_ms')
        if ($t -le $start -or $t -gt $end + 300) { continue }
        $pty = Get-Field $event 'pty'
        if ($null -eq $pty) { continue }
        $seen = $true
        foreach ($key in @('bytes', 'reads', 'wait_us', 'sink_us', 'lock_us', 'parse_us')) { $sum[$key] += [double](Get-Field $pty $key) }
        $sum.max_read = [math]::Max($sum.max_read, [double](Get-Field $pty 'max_read'))
        $sizes = @(Get-Field $pty 'sizes')
        for ($i = 0; $i -lt [math]::Min(5, $sizes.Count); $i++) { $sum.sizes[$i] += [double]$sizes[$i] }
    }
    if (-not $seen -or $sum.wall_ms -le 0) { return $null }
    return $sum
}

# The in-app stages of the cat phase as measurements: what the reader threads got and where
# their time went, so a slow cat shows whether the pseudo console or DuskTerm waits.
function Add-PtyMeasures($Measures, $Stages, [string]$Prefix = 'cat') {
    if ($null -eq $Stages) { return }
    $wallS = $Stages.wall_ms / 1000
    $Measures["$($Prefix)_pty_read_mb_s"] = New-Measure 'MB/s' @([math]::Round($Stages.bytes / 1MB / $wallS, 2))
    $Measures["$($Prefix)_pty_reads_per_s"] = New-Measure '/s' @([math]::Round($Stages.reads / $wallS, 1))
    $Measures["$($Prefix)_pty_mean_read_bytes"] = New-Measure 'B' @([math]::Round($Stages.bytes / [math]::Max(1, $Stages.reads), 0))
    $Measures["$($Prefix)_pty_max_read_bytes"] = New-Measure 'B' @($Stages.max_read)
    $Measures["$($Prefix)_pty_read_wait_pct"] = New-Measure '%' @([math]::Round(100 * $Stages.wait_us / 1000 / $Stages.wall_ms, 1))
    $Measures["$($Prefix)_pty_sink_busy_pct"] = New-Measure '%' @([math]::Round(100 * $Stages.sink_us / 1000 / $Stages.wall_ms, 1))
    $Measures["$($Prefix)_pty_lock_wait_ms"] = New-Measure 'ms' @([math]::Round($Stages.lock_us / 1000, 1))
    if ($Stages.parse_us -gt 0) { $Measures["$($Prefix)_pty_parse_mb_s"] = New-Measure 'MB/s' @([math]::Round($Stages.bytes / 1MB / ($Stages.parse_us / 1e6), 1)) }
    $names = @('lt1k', 'lt4k', 'lt16k', 'lt64k', 'full64k')
    for ($i = 0; $i -lt 5; $i++) { $Measures["$($Prefix)_pty_reads_$($names[$i])"] = New-Measure 'reads' @($Stages.sizes[$i]) }
}

# `duskterm bench-pty`: the same file through the PTY session with no window (see
# apps/duskterm/src/bench_pty.rs). Returns its JSON line as an object.
function Invoke-PtyProbe([string]$File, [string]$Writer, [string]$Sink) {
    $out = Join-Path $Work "bench-pty-$Writer-$Sink.txt"
    $argList = @('bench-pty', "`"$File`"", '--writer', $Writer, '--sink', $Sink)
    if ($DryRun) {
        $shell = (Get-Process -Id $PID).Path
        $process = Start-Process -FilePath $shell -PassThru -ArgumentList (@('-NoProfile', '-File', $Exe) + $argList) `
            -RedirectStandardOutput $out -RedirectStandardError "$out.err"
    } else {
        $process = Start-Process -FilePath $Exe -PassThru -ArgumentList $argList -WorkingDirectory $DataDir `
            -RedirectStandardOutput $out -RedirectStandardError "$out.err"
    }
    if (-not $process.WaitForExit(1000 * $StepTimeoutSec)) {
        try { $process.Kill() } catch { }
        throw "bench-pty $Writer/$Sink did not finish in $StepTimeoutSec s"
    }
    $line = Get-Content -LiteralPath $out -ErrorAction SilentlyContinue | Where-Object { $_ -like '*"bench_pty"*' } | Select-Object -Last 1
    if (-not $line) { throw "bench-pty $Writer/$Sink printed no result (exit $($process.ExitCode))" }
    return ($line | ConvertFrom-Json)
}

# Milliseconds between consecutive acks first..last, from the app's own clock.
function Get-AckGaps($Telemetry, [int]$Before, [int]$Last) {
    $gaps = New-Object System.Collections.Generic.List[double]
    for ($n = $Before + 1; $n -le $Last; $n++) {
        if ($Telemetry.Acks.ContainsKey($n) -and $Telemetry.Acks.ContainsKey($n - 1)) {
            $gaps.Add([double](Get-Field $Telemetry.Acks[$n] 't_ms') - [double](Get-Field $Telemetry.Acks[$n - 1] 't_ms'))
        }
    }
    return , $gaps.ToArray()
}

# ---------------------------------------------------------------- levels

# Runs one phase of a level; a failure is recorded and the next phase still runs.
function Invoke-Phase($Session, [string]$Phase, [scriptblock]$Body) {
    Write-Host "  $Phase"
    if ($Session.Process.HasExited) {
        Add-Failure $script:CurrentLevel $Phase "skipped: DuskTerm is no longer running (exit code $($Session.Process.ExitCode))"
        return
    }
    try { & $Body } catch { Add-Failure $script:CurrentLevel $Phase "$_" }
}

function Wait-Flag([string]$Path, $Session) {
    Wait-Until { Test-Path -LiteralPath $Path } $StepTimeoutSec "the end of the command ($([IO.Path]::GetFileName($Path)))" $Session
}

# A driver `send` line that types $Command and Enter; backslashes are escaped for the driver.
function Format-Send([string]$Command) { 'send ' + $Command.Replace('\', '\\') + '\r' }

# Sends a cmd.exe command line that writes a flag file when done; returns elapsed ms.
function Measure-Shell($Session, [string]$Command, [string]$Flag) {
    $flagPath = Join-Path $DataDir "$Flag.flag"
    Remove-Item -LiteralPath $flagPath -ErrorAction SilentlyContinue
    $watch = [Diagnostics.Stopwatch]::StartNew()
    Send-Driver $Session @(Format-Send "$Command & echo done>`"%DT_BENCH_DATA%\$Flag.flag`"") | Out-Null
    Wait-Flag $flagPath $Session
    return $watch.Elapsed.TotalMilliseconds
}

# Types the bulk writer (PowerShell, one big Write to stdout) into the pane and returns elapsed
# ms, PowerShell start included. The path comes from $env:DT_BENCH_DATA inside PowerShell, so
# no path text is parsed by two shells. PowerShell first writes its language mode to a side
# file and exits 3 unless it is FullLanguage (the .NET calls are blocked otherwise); any error
# exits non-zero ($ErrorActionPreference). The flag says done or fail, and a fail throws with
# the reason instead of leaving a throughput made from an error message.
function Measure-Bulk($Session, [string]$Leaf, [string]$Flag) {
    $flagPath = Join-Path $DataDir "$Flag.flag"
    $modePath = Join-Path $DataDir "$Flag.mode"
    Remove-Item -LiteralPath $flagPath, $modePath -ErrorAction SilentlyContinue
    $ps = "`$ErrorActionPreference='Stop'; Set-Content -Path (`$env:DT_BENCH_DATA+'\$Flag.mode') -Value `$ExecutionContext.SessionState.LanguageMode; " +
        "if (`$ExecutionContext.SessionState.LanguageMode -ne 'FullLanguage') { exit 3 }; " +
        "`$b=[IO.File]::ReadAllBytes(`$env:DT_BENCH_DATA+'\$Leaf'); `$o=[Console]::OpenStandardOutput(); `$o.Write(`$b,0,`$b.Length); `$o.Flush()"
    $line = "powershell -NoProfile -NonInteractive -Command `"$ps`" && echo done>`"%DT_BENCH_DATA%\$Flag.flag`" || echo fail>`"%DT_BENCH_DATA%\$Flag.flag`""
    $watch = [Diagnostics.Stopwatch]::StartNew()
    Send-Driver $Session @(Format-Send $line) | Out-Null
    Wait-Flag $flagPath $Session
    $ms = $watch.Elapsed.TotalMilliseconds
    # The flag can exist before cmd has written its text: wait for content.
    $text = ''
    Wait-Until { $script:flagText = "$(Get-Content -LiteralPath $flagPath -Raw -ErrorAction SilentlyContinue)"; $script:flagText -match '\S' } 10 "the text of $Flag.flag" $Session
    $text = $script:flagText
    if ($text -like 'fail*') {
        $mode = "$(Get-Content -LiteralPath $modePath -Raw -ErrorAction SilentlyContinue)".Trim()
        if ($mode -and $mode -ne 'FullLanguage') { throw "the bulk writer needs FullLanguage PowerShell; the pane's PowerShell runs in $mode" }
        throw "the bulk writer in the pane failed (PowerShell exited non-zero: a missing powershell.exe or an unreadable file); the pane shows its error"
    }
    return $ms
}

function Invoke-Level([string]$Name) {
    $p = $LevelTable[$Name]
    Set-Level $Name
    Write-Host "Level $Name"
    $level = [ordered]@{ name = $Name; params = $p; measurements = [ordered]@{}; memory = [ordered]@{}; modules = @(); failures = 0 }
    $m = $level.measurements
    $failuresBefore = $Failures.Count
    $session = $null
    try {
        $session = Start-Session "level-$Name"
        $m.startup_to_prompt_ms = New-Measure 'ms' @($session.StartupMs)
        if ($DryRun) {
            # Self-test of the ack check: a refused command must fail its phase.
            $refused = $false
            try { Invoke-Driver $session @('action no-such-action') 60 | Out-Null } catch { $refused = "$_" -like '*refused driver command*' }
            if (-not $refused) { Add-Failure $Name 'self-test' 'an unknown driver action was not reported as refused' }
        }
        Wait-Settle 3
        $level.memory.idle_start = Get-AppMemory $session
        $level.memory.idle_start.cpu_percent = Measure-IdleCpu $session 5

        Invoke-Phase $session 'tabs' {
            Set-Mark $session 'tabs'
            $before = $session.Seq
            if ($p.tabs -gt 1) {
                $lines = @(1..($p.tabs - 1) | ForEach-Object { 'action new-tab' })
                $last = Invoke-Driver $session $lines
                Wait-Settle 3
                $after = Get-AppMemory $session
                $level.memory.after_tabs = $after
                $t = Get-Telemetry $session
                $m.tab_open_ms = New-Measure 'ms' (Get-AckGaps $t $before $last)
                $m.ram_per_tab_private_mib = New-Measure 'MiB' @((Get-MiB (($after.private_bytes - $level.memory.idle_start.private_bytes) / ($p.tabs - 1))))
                $m.ram_per_tab_tree_private_mib = New-Measure 'MiB' @((Get-MiB (($after.tree_private_bytes - $level.memory.idle_start.tree_private_bytes) / ($p.tabs - 1))))
            }
        }

        Invoke-Phase $session 'splits' {
            Set-Mark $session 'splits'
            $base = Get-AppMemory $session
            $before = $session.Seq
            $lines = @(1..$p.splits | ForEach-Object { if ($_ % 2) { 'action split-right' } else { 'action split-bottom' } })
            $last = Invoke-Driver $session $lines
            Wait-Settle 3
            $after = Get-AppMemory $session
            $level.memory.after_splits = $after
            $t = Get-Telemetry $session
            [double[]]$gaps = Get-AckGaps $t $before $last
            if ($p.splits -eq 1 -and $t.Acks.ContainsKey($last) -and $t.Marks.ContainsKey('splits')) {
                [double[]]$gaps = @([double](Get-Field $t.Acks[$last] 't_ms') - $t.Marks['splits'])
            }
            $m.split_open_ms = New-Measure 'ms' $gaps
            $m.ram_per_split_private_mib = New-Measure 'MiB' @((Get-MiB (($after.private_bytes - $base.private_bytes) / $p.splits)))
        }

        if (-not $SkipModules) {
            Invoke-Phase $session 'modules' {
                Invoke-Driver $session @('modules') 60 | Out-Null
                $t = Get-Telemetry $session
                $rows = New-Object System.Collections.Generic.List[object]
                foreach ($module in $t.Modules) {
                    $id = Get-Field $module 'id'
                    $defaultOn = [bool](Get-Field $module 'on')
                    try {
                        $first = if ($defaultOn) { 'off' } else { 'on' }
                        $second = if ($defaultOn) { 'on' } else { 'off' }
                        $start = Get-AppMemory $session
                        Invoke-Driver $session @("module $id $first") 60 | Out-Null
                        Wait-Settle 2
                        $mid = Get-AppMemory $session
                        Invoke-Driver $session @("module $id $second") 60 | Out-Null
                        Wait-Settle 2
                        $on = if ($defaultOn) { $start } else { $mid }
                        $off = if ($defaultOn) { $mid } else { $start }
                        $rows.Add([ordered]@{
                                id = $id; default_on = $defaultOn
                                private_on_bytes = $on.private_bytes; private_off_bytes = $off.private_bytes
                                delta_private_kib = [math]::Round(($on.private_bytes - $off.private_bytes) / 1KB, 1)
                                delta_working_set_kib = [math]::Round(($on.working_set_bytes - $off.working_set_bytes) / 1KB, 1)
                            })
                    } catch { Add-Failure $Name "module $id" "$_" }
                }
                $level.modules = $rows.ToArray()
            }
        }

        Invoke-Phase $session 'large output' {
            $size = [int64]$p.cat_mb * 1MB * $Scale
            if (-not (Test-DiskSpace $size)) { throw "not enough free disk space for a $($p.cat_mb) MB file" }
            $file = New-DataFile $p.cat_mb
            $leaf = [IO.Path]::GetFileName($file)
            Set-Mark $session 'cat'
            $times = New-Object System.Collections.Generic.List[double]
            for ($r = 1; $r -le $p.cat_repeats; $r++) {
                if ($p.cat_parallel -le 1) {
                    $times.Add((Measure-Shell $session "type `"%DT_BENCH_DATA%\$leaf`"" "cat-$r"))
                } else {
                    $flags = @()
                    $watch = [Diagnostics.Stopwatch]::StartNew()
                    for ($k = 1; $k -le $p.cat_parallel; $k++) {
                        $flag = "cat-$r-$k"
                        $flags += Join-Path $DataDir "$flag.flag"
                        Remove-Item -LiteralPath $flags[-1] -ErrorAction SilentlyContinue
                        Invoke-Driver $session @((Format-Send "type `"%DT_BENCH_DATA%\$leaf`" & echo done>`"%DT_BENCH_DATA%\$flag.flag`""), 'action pane-nav-next') 60 | Out-Null
                    }
                    foreach ($flag in $flags) { Wait-Flag $flag $session }
                    $times.Add($watch.Elapsed.TotalMilliseconds)
                }
                Invoke-Driver $session @((Format-Send 'cls')) 60 | Out-Null
            }
            Set-Mark $session 'cat-end'
            $m.cat_ms = New-Measure 'ms' $times.ToArray()
            $mbs = @($times | ForEach-Object { [math]::Round(($size / 1MB) * $p.cat_parallel / ($_ / 1000), 2) })
            $m.cat_throughput_mb_s = New-Measure 'MB/s' $mbs
            $t = Get-Telemetry $session
            $m.cat_paint_ms = New-Measure 'ms' (Get-PaintMs $t 'cat' 'cat-end')
            Add-PtyMeasures $m (Get-PtyStages $t 'cat' 'cat-end')
            $level.memory.after_cat = Get-AppMemory $session
            # cmd's `type` writes one line per WriteConsole, so `cat` mostly times cmd. The same
            # file written in large chunks by PowerShell times DuskTerm's own pipeline.
            # The bulk file is at least 100 MB so the stream dominates PowerShell's start (Low's
            # 10 MB file would take a few ms against a startup of hundreds).
            $bulkMb = [math]::Max(100, $p.cat_mb)
            $bulkSize = [int64]$bulkMb * 1MB * $Scale
            if (-not (Test-DiskSpace $bulkSize)) { throw "not enough free disk space for a $bulkMb MB bulk file" }
            $bulkLeaf = [IO.Path]::GetFileName((New-DataFile $bulkMb))
            # PowerShell's own start on a 1-byte file (one run discarded, then the median of three),
            # taken off the timed runs so the throughput is the stream only.
            [IO.File]::WriteAllBytes((Join-Path $DataDir 'bulk-noop.bin'), [byte[]]@(65))
            $starts = New-Object System.Collections.Generic.List[double]
            for ($k = 0; $k -le 3; $k++) {
                $ms = Measure-Bulk $session 'bulk-noop.bin' "cat-bulk-noop-$k"
                Invoke-Driver $session @((Format-Send 'cls')) 60 | Out-Null
                if ($k -gt 0) { $starts.Add($ms) }
            }
            $startup = @($starts | Sort-Object)[1]
            $m.cat_bulk_startup_ms = New-Measure 'ms' $starts.ToArray()
            Set-Mark $session 'cat-bulk'
            $bulkTimes = New-Object System.Collections.Generic.List[double]
            for ($r = 1; $r -le $p.cat_repeats; $r++) {
                $bulkTimes.Add((Measure-Bulk $session $bulkLeaf "cat-bulk-$r"))
                Invoke-Driver $session @((Format-Send 'cls')) 60 | Out-Null
            }
            Set-Mark $session 'cat-bulk-end'
            $m.cat_bulk_ms = New-Measure 'ms' $bulkTimes.ToArray()
            $t = Get-Telemetry $session
            $m.cat_bulk_paint_ms = New-Measure 'ms' (Get-PaintMs $t 'cat-bulk' 'cat-bulk-end')
            $bulkStages = Get-PtyStages $t 'cat-bulk' 'cat-bulk-end'
            Add-PtyMeasures $m $bulkStages 'cat_bulk'
            # Throughput only when it can be trusted; otherwise a reason in cat_bulk_note.
            $note = $null
            if ($null -eq $bulkStages) { $note = 'no PTY samples in the bulk window: the byte check was skipped, no throughput' }
            elseif (-not $DryRun -and $bulkStages.bytes -lt 0.9 * $bulkSize * $p.cat_repeats) {
                throw "cat_bulk: the pane read $([int64]$bulkStages.bytes) bytes for $([int64]($bulkSize * $p.cat_repeats)) written"
            } else {
                $net = @($bulkTimes | ForEach-Object { $_ - $startup })
                $floor = @($bulkTimes | ForEach-Object { [math]::Max(50.0, 0.1 * $_) })
                $ok = $true
                for ($i = 0; $i -lt $net.Count; $i++) { if ($net[$i] -lt $floor[$i]) { $ok = $false } }
                if ($ok) { $m.cat_bulk_throughput_mb_s = New-Measure 'MB/s' @($net | ForEach-Object { [math]::Round(($bulkSize / 1MB) / ($_ / 1000), 2) }) }
                else { $note = "the run minus PowerShell's start (median $([math]::Round($startup)) ms) is below max(50 ms, 10% of the run): no throughput; cat_bulk_pty_read_mb_s is the stream figure" }
            }
            if ($note) { $level.cat_bulk_note = $note }
            $level.memory.after_cat_bulk = Get-AppMemory $session
        }

        # The pseudo console's own throughput, without DuskTerm's window: the Low level only
        # (10 MB file), as each run at ~1 MB/s takes as long as the in-app cat.
        if ($Name -eq 'Low') {
            Invoke-Phase $session 'pty probe' {
                $file = New-DataFile $p.cat_mb
                $mb = (Get-Item -LiteralPath $file).Length / 1MB
                $watch = [Diagnostics.Stopwatch]::StartNew()
                if ($OnWindows) { & cmd.exe /c "type `"$file`" > NUL" } else { & sh -c "cat '$file' > /dev/null" }
                $nulExit = $LASTEXITCODE
                $nulSeconds = $watch.Elapsed.TotalSeconds
                $m.probe_type_to_nul_exit_code = New-Measure 'code' @([double]$nulExit)
                if ($nulExit -ne 0) { Add-Failure $Name 'pty probe' "type to NUL exited with code $nulExit" }
                else { $m.probe_type_to_nul_mb_s = New-Measure 'MB/s' @([math]::Round($mb / [math]::Max(0.001, $nulSeconds), 2)) }
                $runs = New-Object System.Collections.Generic.List[object]
                foreach ($run in @(@('type', 'null'), @('type', 'parse'), @('bulk', 'null'), @('bulk', 'parse'))) {
                    try {
                        $r = Invoke-PtyProbe $file $run[0] $run[1]
                        $runs.Add($r)
                        $key = "probe_$($run[0])_$($run[1])"
                        if ($null -eq $r.exit_code) { throw "the writer's exit code is unknown" }
                        $m["$($key)_exit_code"] = New-Measure 'code' @([double]$r.exit_code)
                        # A failed writer (cmd's error text, a PowerShell error) gives no throughput.
                        if ([int]$r.exit_code -ne 0) { throw "the writer exited with code $($r.exit_code) after $($r.pty_bytes) bytes" }
                        $m["$($key)_mb_s"] = New-Measure 'MB/s' @([double]$r.file_mb_s)
                        $m["$($key)_mean_read_bytes"] = New-Measure 'B' @([double]$r.mean_read)
                    } catch { Add-Failure $Name 'pty probe' "$($run[0])/$($run[1]): $_" }
                }
                $level.pty_probe = $runs.ToArray()
            }
        }

        Invoke-Phase $session 'short commands' {
            Set-Mark $session 'commands'
            $count = [int][math]::Max(5, $p.commands * $Scale)
            $flag = Join-Path $DataDir 'commands.flag'
            Remove-Item -LiteralPath $flag -ErrorAction SilentlyContinue
            $watch = [Diagnostics.Stopwatch]::StartNew()
            $burst = (@(1..$count | ForEach-Object { "echo $_" }) -join '\r') + '\r'
            Send-Driver $session @("send $burst", (Format-Send "echo done>`"%DT_BENCH_DATA%\commands.flag`"")) | Out-Null
            Wait-Flag $flag $session
            $total = $watch.Elapsed.TotalMilliseconds
            Set-Mark $session 'commands-end'
            $m.short_commands_total_ms = New-Measure 'ms' @($total)
            $m.short_command_ms = New-Measure 'ms' @($total / $count)
            $m.short_commands_paint_ms = New-Measure 'ms' (Get-PaintMs (Get-Telemetry $session) 'commands' 'commands-end')
        }

        Invoke-Phase $session 'scrollback fill' {
            Set-Mark $session 'scrollback'
            $lines = [int][math]::Max(100, $p.scrollback * $Scale)
            $base = Get-AppMemory $session
            $ms = Measure-Shell $session "for /L %i in (1,1,$lines) do @echo scrollback line %i" 'scrollback'
            Wait-Settle 2
            $after = Get-AppMemory $session
            $level.memory.after_scrollback = $after
            $m.scrollback_fill_ms = New-Measure 'ms' @($ms)
            $m.scrollback_ram_delta_mib = New-Measure 'MiB' @((Get-MiB ($after.private_bytes - $base.private_bytes)))
        }

        Invoke-Phase $session 'resize storm' {
            Set-Mark $session 'resize'
            $before = $session.Seq
            $sizes = @('1280 800', '900 600', '1600 1000', '700 450')
            $lines = @(0..($p.resizes - 1) | ForEach-Object { "resize $($sizes[$_ % $sizes.Count])" })
            $last = Invoke-Driver $session $lines
            Invoke-Driver $session @('resize 1280 800') 60 | Out-Null
            Wait-Settle 1
            Set-Mark $session 'resize-end'
            $t = Get-Telemetry $session
            if ($t.Acks.ContainsKey($last) -and $t.Acks.ContainsKey($before + 1)) {
                $m.resize_storm_ms = New-Measure 'ms' @([double](Get-Field $t.Acks[$last] 't_ms') - [double](Get-Field $t.Acks[$before + 1] 't_ms'))
            }
            $m.resize_paint_ms = New-Measure 'ms' (Get-PaintMs $t 'resize' 'resize-end')
            $level.gpu_after_resize_storm = Get-GpuCounters $t
        }

        Invoke-Phase $session 'idle after' {
            Wait-Settle 5
            $level.memory.idle_end = Get-AppMemory $session
            $level.memory.idle_end.cpu_percent = Measure-IdleCpu $session 5
            $t = Get-Telemetry $session
            $samples = @($t.Events | Where-Object { (Get-Field $_ 'event') -eq 'sample' })
            if ($samples.Count) {
                $lastSample = $samples[-1]
                $level.memory.idle_end.telemetry_private_bytes = Get-Field $lastSample 'private_bytes'
                $level.memory.idle_end.telemetry_working_set_bytes = Get-Field $lastSample 'working_set_bytes'
            }
            if ($t.Gpu -and -not $script:Renderer) {
                $script:Renderer = [ordered]@{
                    device = Get-Field $t.Gpu 'device'; driver = Get-Field $t.Gpu 'driver'
                    driver_info = Get-Field $t.Gpu 'driver_info'; software = Get-Field $t.Gpu 'software'
                }
            }
            Save-ConPty $t
            if ($OnWindows -and $script:Renderer) {
                try {
                    $warp = [bool]((Get-Process -Id $session.Process.Id).Modules | Where-Object { $_.ModuleName -ieq 'd3d10warp.dll' })
                    $script:Renderer.warp_loaded = $warp
                } catch { }
            }
        }
    } catch {
        Add-Failure $Name 'session' "$_"
    } finally {
        Stop-Session $session
        try { Save-GpuState $session $level } catch { Add-Failure $Name 'gpu telemetry' "$_" }
        if ($session -and (Test-Path $session.Err)) {
            $log = @(Get-Content -LiteralPath $session.Err -Tail 40 -ErrorAction SilentlyContinue)
            $hotpath = Join-Path $session.Dir 'hotpath.json'
            if (Test-Path $hotpath) {
                $outDir = Join-Path $Root 'results'
                New-Item -ItemType Directory -Force -Path $outDir | Out-Null
                $copy = Join-Path $outDir "duskterm-bench-$Machine-$($started.ToString('yyyy-MM-dd'))-hotpath-$Name.json"
                [IO.File]::WriteAllText($copy, (Protect-Text (Read-Shared $hotpath)), $Utf8)
            }
            if ($log.Count) { $script:Logs[$Name] = @($log | ForEach-Object { Protect-Text ($_ -replace "\x1b\[[0-9;?]*[A-Za-z]", '') }) }
        }
    }
    $level.failures = $Failures.Count - $failuresBefore
    return $level
}

# Startup phases of one launch, from the app's $DT_PROBE_PHASES lines: milliseconds since the
# process was created (Windows' creation time of the process, against the app's wall clock),
# sorted by time. `launch_ms` is the harness's own cost: the Start-Process call to the creation.
function Get-StartupPhases($Session) {
    $created = $null
    try { $created = $Session.Process.StartTime.ToUniversalTime() } catch { }
    $phases = [ordered]@{}
    $launch = $null
    if ($created) {
        $createdUs = ($created.Ticks - 621355968000000000) / 10
        $launch = [math]::Round(($created - $Session.LaunchUtc).TotalMilliseconds, 1)
        $rows = foreach ($line in ((Read-Shared $Session.Phases) -split "`n")) {
            $line = $line.Trim()
            if (-not $line) { continue }
            try { $row = $line | ConvertFrom-Json } catch { continue }
            $name = Get-Field $row 'phase'
            $unix = Get-Field $row 'unix_us'
            if ($name -and $null -ne $unix) { [pscustomobject]@{ name = [string]$name; ms = [math]::Round(([double]$unix - $createdUs) / 1000, 1) } }
        }
        foreach ($row in @($rows | Sort-Object ms)) { $phases[$row.name] = $row.ms }
    }
    return [ordered]@{ launch_ms = $launch; phases_ms = $phases }
}

function Measure-Startup {
    Set-Level 'startup'
    Write-Host 'Startup (cold, then warm)'
    $times = New-Object System.Collections.Generic.List[double]
    $runs = New-Object System.Collections.Generic.List[object]
    for ($run = 1; $run -le $StartupRuns; $run++) {
        $session = $null
        try {
            $session = Start-Session "startup-$run" -ProbeOnly
            $times.Add($session.StartupMs)
            # The prompt is painted, and the first frame known, a little after `ready` (the
            # first paint after any output); a launch that never gets there keeps what it has.
            $phasesFile = $session.Phases
            try { Wait-Until { $t = Read-Shared $phasesFile; $t.Contains('"prompt_painted"') -and $t.Contains('"first_frame"') } 3 'the prompt phases' $session } catch { }
            $entry = [ordered]@{ run = $run; kind = $(if ($run -eq 1) { 'cold' } else { 'warm' }); ready_ms = [math]::Round($session.StartupMs, 1) }
            $phases = Get-StartupPhases $session
            foreach ($key in $phases.Keys) { $entry[$key] = $phases[$key] }
            $runs.Add($entry)
        } catch { Add-Failure 'startup' "run $run" "$_" }
        finally { Stop-Session $session }
        Wait-Settle 1
    }
    $all = $times.ToArray()
    # Median of every phase over the warm launches, in time order.
    $warm = @($runs | Where-Object { $_.kind -eq 'warm' })
    $names = New-Object System.Collections.Generic.List[string]
    foreach ($entry in $warm) { foreach ($name in $entry.phases_ms.Keys) { if (-not $names.Contains($name)) { $names.Add($name) } } }
    $medians = @(foreach ($name in $names) {
            $stats = Get-Stats @($warm | ForEach-Object { if ($_.phases_ms.Contains($name)) { $_.phases_ms[$name] } })
            if ($stats) { [pscustomobject]@{ name = $name; ms = $stats.median } }
        })
    $warmPhases = [ordered]@{}
    foreach ($row in @($medians | Sort-Object ms)) { $warmPhases[$row.name] = $row.ms }
    $result = [ordered]@{
        definition = 'process start to the first shell prompt painted; cold = first launch of this run (the OS file cache may still hold the files), warm = the following launches'
        cold_ms = if ($all.Count) { [math]::Round($all[0], 1) } else { $null }
        warm_ms = New-Measure 'ms' @($all | Select-Object -Skip 1)
        phases_definition = 'per launch: ready_ms = Start-Process to the probe ready line (as cold_ms/warm_ms); launch_ms = Start-Process to the process creation time Windows reports; phases_ms = milliseconds from the process creation to each app phase (main, gpu_check, inside the platform setup: dwrite_factory = DirectWrite factory, dxgi_factory, adapters_enumerated = adapter descriptions and outputs (no device), d3d_device = Direct3D 11 device on the chosen adapter only, system_fonts = system font collection loaded on a background thread (may come before d3d_device), text_system = DirectWrite text system ready (waits for system_fonts); gpu_device = the whole platform setup (OLE, DirectX devices, DirectWrite), fonts_registered, window_created = window, swap chain and shaders (dcomp_device = DirectComposition device inside it), config_loaded, modules_started, watchers_started, view_new, pty_spawn_started/pty_spawned = ConPTY and the shell process created on a background thread, window_opened, first_paint_end, frame_requested, first_frame = first frame presented (upper bound, at most one vsync late), first_pty_output, prompt_output = the cursor left column 0, prompt_painted); the creation time may be coarse (up to 16 ms)'
        runs = $runs.ToArray()
        warm_phases_median_ms = $warmPhases
    }
    return $result
}

# ---------------------------------------------------------------- run

$script:Renderer = $null
$script:Logs = [ordered]@{}
if ($ConPty -eq 'system') { $env:DUSKTERM_CONPTY = 'system' } else { Remove-Item Env:DUSKTERM_CONPTY -ErrorAction SilentlyContinue }
$ExeDir = if ($DryRun) { $Root } else { Split-Path -Parent (Resolve-Path -LiteralPath $Exe).Path }
$script:ConPtyInfo = Get-ConPtyFiles $ExeDir
$started = Get-Date
Write-Host "DuskTerm benchmark kit, machine '$Machine'$(if ($DryRun) { ' (dry run)' })"
$harnessStart = (Get-Process -Id $PID).TotalProcessorTime.TotalMilliseconds
Start-LoadSampler
$levelResults = @()
try {
    $system = Get-SystemInfo
    $build = Get-BuildInfo $Exe
    $startup = Measure-Startup
    foreach ($name in $LevelTable.Keys) {
        if ($Levels -contains $name) { $levelResults += Invoke-Level $name }
    }
    Set-Level 'end'
} finally {
    Stop-LoadSampler
}
# The harness's own CPU (this script and its load sampler), so its cost can be judged on a
# weak PC: percent of one core over the whole run.
$harnessMs = (Get-Process -Id $PID).TotalProcessorTime.TotalMilliseconds - $harnessStart
$harness = [ordered]@{
    cpu_ms = [math]::Round($harnessMs, 0)
    cpu_percent_of_one_core = [math]::Round(100 * $harnessMs / [math]::Max(1, $Clock.Elapsed.TotalMilliseconds), 2)
    load_sample_query_ms = New-Measure 'ms' @($LoadShared.QueryMs | ForEach-Object { [double]$_ })
}

$LoadSamples = @($LoadShared.Samples)
$load = [ordered]@{}
foreach ($group in @($LoadSamples | Group-Object { $_.level })) {
    $load[$group.Name] = [ordered]@{
        cpu_percent = New-Measure '%' @($group.Group | ForEach-Object { $_.cpu_percent } | Where-Object { $null -ne $_ })
        ram_used_percent = New-Measure '%' @($group.Group | ForEach-Object { $_.ram_used_percent } | Where-Object { $null -ne $_ })
        gpu_percent = New-Measure '%' @($group.Group | ForEach-Object { $_.gpu_percent } | Where-Object { $null -ne $_ })
    }
}

# The updater's state in the run's own config. It is off by default, so a benchmark never
# reaches the network; a result that shows a check was made is not comparable.
function Get-UpdaterState {
    $state = [ordered]@{ enabled = $false; url_set = $false; checked = $false }
    $path = Join-Path $ConfigDir 'config.toml'
    if (-not (Test-Path -LiteralPath $path)) { return $state }
    $section = ''
    foreach ($line in [IO.File]::ReadAllLines($path)) {
        $t = $line.Trim()
        if ($t -match '^\[([^\]]+)\]$') { $section = $Matches[1].Trim(); continue }
        if ($section -eq 'modules' -and $t -match '^"?updater"?\s*=\s*true\b') { $state.enabled = $true }
        if ($section -eq 'module_settings.updater') {
            if ($t -match '^url\s*=\s*"\s*[^"\s]') { $state.url_set = $true }
            if ($t -match '^last_check\s*=\s*\d') { $state.checked = $true }
        }
    }
    return $state
}
$updater = Get-UpdaterState

$result = [ordered]@{
    schema = $SchemaVersion
    machine = $Machine
    date = $started.ToString('yyyy-MM-dd')
    dry_run = [bool]$DryRun
    duration_s = [math]::Round($Clock.Elapsed.TotalSeconds, 1)
    system = $system
    renderer = $script:Renderer
    conpty = $script:ConPtyInfo
    build = $build
    startup = $startup
    levels = $levelResults
    machine_load = $load
    harness = $harness
    updater = $updater
    failures = $Failures.ToArray()
    logs = $script:Logs
}

$outDir = Join-Path $Root 'results'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$base = Join-Path $outDir "duskterm-bench-$Machine-$($result.date)"
$json = Protect-Text ($result | ConvertTo-Json -Depth 8)
[IO.File]::WriteAllText("$base.json", $json, $Utf8)

# Readable summary.
$text = New-Object System.Text.StringBuilder
function Add-Line([string]$Line) { [void]$text.AppendLine($Line) }
Add-Line "DuskTerm benchmark: $Machine, $($result.date)$(if ($DryRun) { ' (DRY RUN, not a measurement)' })"
if ($system.os) { Add-Line "Windows: $($system.os.caption) $($system.os.version)" }
if ($system.cpu) { Add-Line "CPU: $($system.cpu.name), $($system.cpu.logical) threads" }
if ($system.ram_bytes) { Add-Line "RAM: $([math]::Round($system.ram_bytes / 1GB, 1)) GiB" }
foreach ($gpu in $system.gpus) { Add-Line "GPU: $($gpu.name) (driver $($gpu.driver_version))" }
if ($script:Renderer) { Add-Line "Renderer: $($script:Renderer.device), software=$($script:Renderer.software)" }
Add-Line "Build: $($build.variant), $([math]::Round([double]$build.size_bytes / 1MB, 1)) MB"
Add-Line "ConPTY: $($script:ConPtyInfo.used) (requested $ConPty, conpty.dll $(if ($script:ConPtyInfo.dll_present) { "present $($script:ConPtyInfo.dll_version)" } else { 'absent' }), hosts $($script:ConPtyInfo.hosts -join ', '))"
Add-Line "Updater: enabled $($updater.enabled), feed set $($updater.url_set), checked $($updater.checked)"
Add-Line "Startup to prompt: cold $($startup.cold_ms) ms, warm median $(if ($startup.warm_ms.n) { $startup.warm_ms.median }) ms"
$coldRun = @($startup.runs | Where-Object { $_.kind -eq 'cold' }) | Select-Object -First 1
if ($startup.warm_phases_median_ms.Count) {
    Add-Line '  phase (ms since process creation)  cold      warm median'
    foreach ($name in $startup.warm_phases_median_ms.Keys) {
        $cold = if ($coldRun -and $coldRun.phases_ms.Contains($name)) { $coldRun.phases_ms[$name] } else { '-' }
        Add-Line ('  {0,-34} {1,8} {2,10}' -f $name, $cold, $startup.warm_phases_median_ms[$name])
    }
}
foreach ($level in $levelResults) {
    Add-Line ''
    Add-Line "== $($level.name) =="
    foreach ($key in $level.measurements.Keys) {
        $entry = $level.measurements[$key]
        if ($entry.n) { Add-Line ('  {0,-30} min {1,10}  median {2,10}  p95 {3,10} {4}' -f $key, $entry.min, $entry.median, $entry.p95, $entry.unit) }
    }
    foreach ($key in $level.memory.Keys) {
        $mem = $level.memory[$key]
        if ($mem -and $null -ne $mem.private_bytes) {
            Add-Line ('  RAM {0,-26} private {1,8} MiB  working set {2,8} MiB  tree private {3,8} MiB' -f $key, (Get-MiB $mem.private_bytes), (Get-MiB $mem.working_set_bytes), (Get-MiB $mem.tree_private_bytes))
        }
    }
    foreach ($module in $level.modules) { Add-Line ('  module {0,-24} {1,9} KiB private' -f $module.id, $module.delta_private_kib) }
    Add-Line "  failures: $($level.failures)"
}
Add-Line ''
Add-Line "Failures: $($Failures.Count)"
foreach ($failure in $Failures) { Add-Line "  [$($failure.level)/$($failure.phase)] $($failure.message)" }
[IO.File]::WriteAllText("$base.txt", (Protect-Text $text.ToString()), $Utf8)

Remove-Item -LiteralPath $Work -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "Results: $base.json and $base.txt"
