<#
.SYNOPSIS
  Stand-in for the instrumented DuskTerm in `run.ps1 -DryRun`. Not part of the kit.
.DESCRIPTION
  Speaks the same files as the real build: writes the probe `ready` line, the startup phases
  ($DT_PROBE_PHASES), telemetry `start`,
  `gpu`, `modules` and `sample` lines, follows $DT_BENCH_DRIVER and acknowledges each command.
  A `send` that ends with `echo done>"<flag>"` creates that flag, %VARS% expanded, as cmd.exe
  would after the command. Numbers are synthetic: they only exercise the script and the schema.
#>
$ErrorActionPreference = 'Stop'
# `bench-pty <file> --writer W --sink S`: one synthetic result line, as the real build prints.
if ($args.Count -ge 1 -and $args[0] -eq 'bench-pty') {
    $bytes = (Get-Item -LiteralPath $args[1].Trim('"')).Length
    $writer = $args[3]
    $sink = $args[5]
    "{`"event`":`"bench_pty`",`"os`":`"dry-run`",`"writer`":`"$writer`",`"sink`":`"$sink`",`"exit_code`":0,`"file_bytes`":$bytes,`"total_s`":0.2,`"first_byte_s`":0.05,`"stream_s`":0.1,`"file_mb_s`":42.0,`"pty_bytes`":$bytes,`"pty_mb_s`":42.0,`"reads`":10,`"mean_read`":1024,`"max_read`":65536,`"sink_ms`":1.0}"
    exit 0
}
$utf8 = New-Object System.Text.UTF8Encoding($false)
$clock = [Diagnostics.Stopwatch]::StartNew()
$telemetry = $env:DT_TELEMETRY_FILE
$driver = $env:DT_BENCH_DRIVER
$random = New-Object System.Random 7
$modules = @(@{ id = 'ai'; on = $true }, @{ id = 'linkifier'; on = $true }, @{ id = 'docker'; on = $false })
$state = @{ tabs = 1; panes = 1; private = 30MB; resizes = 0 }

function Write-Telemetry([string]$Body) {
    if ($telemetry) { [IO.File]::AppendAllText($telemetry, "{`"t_ms`":$($clock.ElapsedMilliseconds),$Body}`n", $utf8) }
}

# Startup phases as the app writes them to $DT_PROBE_PHASES: wall clock in microseconds.
function Write-Phase([string]$Name) {
    if (-not $env:DT_PROBE_PHASES) { return }
    $unix = [int64](([DateTime]::UtcNow.Ticks - 621355968000000000) / 10)
    [IO.File]::AppendAllText($env:DT_PROBE_PHASES, "{`"phase`":`"$Name`",`"t_us`":$([int64]($clock.Elapsed.Ticks / 10)),`"unix_us`":$unix}`n", $utf8)
}

foreach ($phase in @('main', 'gpu_check', 'dwrite_factory', 'dxgi_factory', 'adapters_enumerated', 'system_fonts', 'd3d_device', 'text_system', 'gpu_device', 'fonts_registered', 'dcomp_device', 'window_created', 'config_loaded', 'pty_spawn_started', 'window_opened', 'pty_spawned', 'first_paint_end')) {
    Write-Phase $phase
    Start-Sleep -Milliseconds (10 + $random.Next(20))
}
Start-Sleep -Milliseconds (50 + $random.Next(50))
Write-Phase 'first_pty_output'
[IO.File]::AppendAllText($env:DT_PROBE_FILE, "{`"event`":`"ready`",`"t_ns`":1,`"pid`":$PID}`n", $utf8)
foreach ($phase in @('first_frame', 'prompt_output', 'prompt_painted')) {
    Start-Sleep -Milliseconds (5 + $random.Next(10))
    Write-Phase $phase
}
if (-not $telemetry) { while ($true) { Start-Sleep -Seconds 1 } }
# The ConPTY choice of the real build: conpty.dll next to the executable (the kit folder, one
# level up from dryrun) unless DUSKTERM_CONPTY=system.
$conpty = if ($env:DUSKTERM_CONPTY -ne 'system' -and (Test-Path -LiteralPath (Join-Path (Split-Path -Parent $PSScriptRoot) 'conpty.dll'))) { 'bundled' } else { 'system' }
Write-Telemetry "`"event`":`"start`",`"version`":`"0.0.0`",`"os`":`"dry-run`",`"arch`":`"x86_64`",`"interval_ms`":250,`"conpty`":`"$conpty`""
Write-Telemetry '"event":"gpu","device":"Fake Adapter","driver":"fake","driver_info":"dry run","software":true'
$done = 0
$nextSample = 0
while ($true) {
    if ($clock.ElapsedMilliseconds -ge $nextSample) {
        $nextSample = $clock.ElapsedMilliseconds + 250
        $paints = @(1..(2 + $random.Next(4)) | ForEach-Object { 300 + $random.Next(2500) }) -join ','
        $private = $state.private + $state.tabs * 4MB + $state.panes * 2MB
        $gpu = "`"gpu_device_lost`":0,`"gpu_recovered`":0,`"gpu_recovery_failed`":0,`"gpu_swap_chain_recreated`":0,`"gpu_resize_buffers`":$($state.resizes),`"gpu_resizes_coalesced`":0,`"gpu_frames_skipped`":0"
        Write-Telemetry "`"event`":`"sample`",`"private_bytes`":$private,`"working_set_bytes`":$($private + 20MB),`"cpu_ms`":$($clock.ElapsedMilliseconds / 50),`"paint_us`":[$paints],$gpu,`"pty`":{`"bytes`":262144,`"reads`":8,`"max_read`":65536,`"sizes`":[1,2,3,1,1],`"wait_us`":1000,`"sink_us`":5000,`"lock_us`":100,`"parse_us`":4000}"
    }
    $text = if (Test-Path $driver) { [IO.File]::ReadAllText($driver) } else { '' }
    $end = $text.LastIndexOf("`n")
    [string[]]$lines = if ($end -ge 0) { $text.Substring(0, $end).Split("`n") } else { @() }
    for ($i = $done; $i -lt $lines.Count; $i++) {
        $line = $lines[$i].TrimEnd("`r")
        $done = $i + 1
        $ok = $true
        $verb, $rest = $line.Split(' ', 2)
        switch ($verb) {
            'action' {
                # As the real driver: only built-in action ids are accepted.
                if ($rest -notin @('new-tab', 'split-right', 'split-bottom', 'pane-nav-next')) { $ok = $false }
                elseif ($rest -eq 'new-tab') { $state.tabs++ } elseif ($rest -like 'split-*') { $state.panes++ }
            }
            'send' {
                $flag = [regex]::Match($rest, 'echo done>"([^"]+)"')
                if ($flag.Success) {
                    $path = [regex]::Replace($flag.Groups[1].Value, '%([A-Za-z_]+)%', { param($m) [Environment]::GetEnvironmentVariable($m.Groups[1].Value) })
                    $path = $path.Replace('\\', '\').Replace('\', [IO.Path]::DirectorySeparatorChar)
                    Start-Sleep -Milliseconds (20 + $random.Next(60))
                    [IO.File]::WriteAllText($path, 'done', $utf8)
                }
            }
            'module' {
                $id, $want = $rest.Split(' ')
                foreach ($module in $modules) { if ($module.id -eq $id) { $module.on = ($want -eq 'on') } }
                $state.private += if ($want -eq 'on') { 512KB } else { -512KB }
            }
            'modules' {
                $list = @($modules | ForEach-Object { "{`"id`":`"$($_.id)`",`"on`":$($_.on.ToString().ToLower())}" }) -join ','
                Write-Telemetry "`"event`":`"modules`",`"modules`":[$list]"
            }
            'mark' { Write-Telemetry "`"event`":`"mark`",`"name`":`"$rest`"" }
            'resize' { Start-Sleep -Milliseconds 2; $state.resizes++ }
            'gpu' { }
            'quit' { Write-Telemetry "`"event`":`"ack`",`"n`":$done,`"ok`":true"; exit 0 }
            default { $ok = $false }
        }
        Write-Telemetry "`"event`":`"ack`",`"n`":$done,`"ok`":$($ok.ToString().ToLower())"
    }
    Start-Sleep -Milliseconds 30
}
