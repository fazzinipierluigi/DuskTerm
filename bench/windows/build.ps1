<#
.SYNOPSIS
  Builds DuskTerm natively on Windows (MSVC toolchain), the laptop candidate for the build
  method. Puts duskterm.exe next to run.ps1 and writes a build report.
.DESCRIPTION
  Needs a DuskTerm source tree (-Source), Rust from rustup (rust-toolchain.toml picks the
  version), Visual Studio Build Tools with "Desktop development with C++", and the Windows SDK,
  which provides fxc.exe for GPUI's DirectX shaders.

  Writes results\build-<machine>-<date>.json: toolchain versions, build time, executable sizes
  and, on failure, the last lines of the compiler output. No user name, host name or path.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\build.ps1 -Machine laptop -Source C:\src\DuskTerm
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidatePattern('^[A-Za-z0-9_-]{1,32}$')][string]$Machine,
    # The DuskTerm source tree. Default: two folders up, when this script runs from bench\windows.
    [string]$Source = '',
    [ValidateRange(1, 64)][int]$Jobs = [math]::Max(1, [Environment]::ProcessorCount - 1),
    # Also builds the plain product (no bench-telemetry), to report its size.
    [switch]$Product,
    # Also builds duskterm-hotpath.exe (bench-telemetry, hotpath, hotpath-alloc).
    [switch]$Hotpath
)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$Root = $PSScriptRoot
$Utf8 = New-Object System.Text.UTF8Encoding($false)
$Target = 'x86_64-pc-windows-msvc'
if (-not $Source) { $Source = Split-Path (Split-Path $Root -Parent) -Parent }
if (-not (Test-Path (Join-Path $Source 'apps\duskterm\Cargo.toml'))) {
    throw "No DuskTerm source tree at -Source. Pass the folder that holds Cargo.toml and apps\duskterm."
}

function Protect-Text([string]$Text) {
    foreach ($pair in @(@($Source, '<source>'), @($env:USERPROFILE, '<home>'), @($env:LOCALAPPDATA, '<localappdata>'),
            @($env:TEMP, '<temp>'), @($env:USERNAME, '<user>'), @($env:COMPUTERNAME, '<host>'))) {
        if ($pair[0] -and $pair[0].Length -ge 3) { $Text = [regex]::Replace($Text, [regex]::Escape($pair[0]), $pair[1], 'IgnoreCase') }
    }
    return $Text
}

# Runs a native program and returns its output lines as strings, stderr included, with its
# exit code in $LASTEXITCODE. Windows PowerShell 5.1 turns redirected stderr lines into
# errors, which 'Stop' makes terminating (cargo prints "Compiling..." there), so native calls
# run with 'Continue' and are judged by their exit code only.
function Invoke-Native([string]$Command, [string[]]$Arguments) {
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { & $Command @Arguments 2>&1 | ForEach-Object { "$_" } } finally { $ErrorActionPreference = $saved }
}

function Get-Version([string]$Command, [string[]]$Arguments) {
    if (-not (Get-Command $Command -ErrorAction SilentlyContinue)) { return $null }
    try {
        # The first call of rustup may print a toolchain download on stderr: keep the version line.
        $lines = @(Invoke-Native $Command $Arguments)
        if ($LASTEXITCODE -ne 0) { return $null }
        $line = $lines | Where-Object { $_ -match '^\S+ \d+\.\d+' } | Select-Object -Last 1
        if (-not $line) { $line = $lines | Select-Object -Last 1 }
        return "$line".Trim()
    } catch { return $null }
}

# fxc.exe: GPUI_FXC_PATH, PATH, or the newest Windows 10/11 SDK.
function Find-Fxc {
    if ($env:GPUI_FXC_PATH -and (Test-Path $env:GPUI_FXC_PATH)) { return $env:GPUI_FXC_PATH }
    $onPath = Get-Command fxc.exe -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    if (-not ${env:ProgramFiles(x86)}) { return $null }
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $found = Get-ChildItem -Path $kits -Filter fxc.exe -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.Directory.Name -eq 'x64' } | Sort-Object { $_.Directory.Parent.Name } -Descending | Select-Object -First 1
    if ($found) { return $found.FullName }
    return $null
}

$report = [ordered]@{
    schema = 'duskterm-build/1'; machine = $Machine; date = (Get-Date).ToString('yyyy-MM-dd')
    method = 'msvc-laptop'; target = $Target; jobs = $Jobs
    tools = [ordered]@{ rustc = (Get-Version 'rustc' @('--version')); cargo = (Get-Version 'cargo' @('--version')); fxc = $null; msvc_linker = $null }
    builds = @(); ok = $false; failure = $null
}

$fxc = Find-Fxc
if ($fxc) {
    $env:GPUI_FXC_PATH = $fxc
    # Only the SDK version goes in the report, never the path.
    $report.tools.fxc = if ($fxc -match '[\\/](\d+\.\d+\.\d+\.\d+)[\\/]') { "Windows SDK $($Matches[1])" } else { 'found' }
}
$vswhere = if (${env:ProgramFiles(x86)}) { Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe' } else { '' }
if ($vswhere -and (Test-Path $vswhere)) {
    $report.tools.msvc_linker = (& $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property catalog_productDisplayVersion 2>$null | Select-Object -First 1)
}

$variants = @(@{ name = 'bench'; features = 'bench-telemetry'; output = 'duskterm.exe' })
if ($Hotpath) { $variants += @{ name = 'hotpath'; features = 'bench-telemetry,hotpath,hotpath-alloc'; output = 'duskterm-hotpath.exe' } }
if ($Product) { $variants += @{ name = 'product'; features = ''; output = $null } }

try {
    if (-not $report.tools.cargo) { throw 'cargo not found: install Rust from https://rustup.rs' }
    if (-not $fxc) { throw 'fxc.exe not found: install the Windows SDK (Visual Studio Installer, "Windows 11 SDK"), or set GPUI_FXC_PATH' }
    Push-Location $Source
    try {
        foreach ($variant in $variants) {
            Write-Host "Building $($variant.name)..."
            $arguments = @('build', '-p', 'duskterm', '--release', '--locked', '--target', $Target, '-j', "$Jobs")
            if ($variant.features) { $arguments += @('--features', $variant.features) }
            $log = Join-Path ([IO.Path]::GetTempPath()) "duskterm-build-$PID.log"
            $watch = [Diagnostics.Stopwatch]::StartNew()
            Invoke-Native 'cargo' $arguments | Tee-Object -FilePath $log | Out-Host
            $code = $LASTEXITCODE
            $seconds = [math]::Round($watch.Elapsed.TotalSeconds, 1)
            $exe = Join-Path $Source "target\$Target\release\duskterm.exe"
            $entry = [ordered]@{ variant = $variant.name; features = $variant.features; seconds = $seconds; ok = ($code -eq 0); size_bytes = $null }
            if ($code -ne 0) {
                $entry.log_tail = @(Get-Content $log -Tail 30 | ForEach-Object { Protect-Text $_ })
                $report.builds += $entry
                throw "cargo build failed for $($variant.name) (exit $code)"
            }
            $entry.size_bytes = (Get-Item $exe).Length
            if ($variant.output) { Copy-Item -Force $exe (Join-Path $Root $variant.output) }
            $report.builds += $entry
            Remove-Item $log -ErrorAction SilentlyContinue
        }
    } finally { Pop-Location }
    # git is optional: a source tree copied without it still gets its build report.
    $commit = $null
    if (Get-Command git -ErrorAction SilentlyContinue) {
        try {
            $out = @(Invoke-Native 'git' @('-C', $Source, 'rev-parse', '--short', 'HEAD'))
            if ($LASTEXITCODE -eq 0 -and $out) { $commit = "$($out[-1])".Trim() }
        } catch { }
    }
    $info = [ordered]@{ variant = 'msvc-laptop'; target = $Target; profile = 'release'; features = 'default,bench-telemetry'; commit = $commit }
    [IO.File]::WriteAllText((Join-Path $Root 'build-info.json'), ($info | ConvertTo-Json), $Utf8)
    $report.ok = $true
} catch {
    $report.failure = Protect-Text "$_"
    Write-Warning $report.failure
}

$outDir = Join-Path $Root 'results'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$file = Join-Path $outDir "build-$Machine-$($report.date).json"
[IO.File]::WriteAllText($file, (Protect-Text ($report | ConvertTo-Json -Depth 6)), $Utf8)
Write-Host "Build report: $file"
if (-not $report.ok) { exit 1 }
