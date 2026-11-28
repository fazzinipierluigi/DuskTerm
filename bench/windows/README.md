# DuskTerm Windows benchmark kit

The kit measures DuskTerm on a Windows machine so we can choose optimizations, check
compatibility and pick the build method. Run it on each machine, then send back the
`results` folder.

## What is in the zip

| File | What it is |
|---|---|
| `duskterm.exe` | DuskTerm with the `bench-telemetry` feature (see below) |
| `duskterm-hotpath.exe` | Optional. The same build with `hotpath` and `hotpath-alloc` too. Its memory figures are higher, because the allocator is wrapped |
| `run.ps1` | The benchmark |
| `build.ps1` | Builds `duskterm.exe` on this machine with the MSVC toolchain (laptop candidate) |
| `build-info.json` | How `duskterm.exe` was built: variant, target, features, commit, and the bundled ConPTY version (absent in the system kit) |
| `conpty.dll`, `OpenConsole.exe`, `LICENSE-ConPTY.txt` | Default kit only: Microsoft's ConPTY and its console host (MIT, from the official NuGet package), used instead of the system console host, as the product ships them |

There are two kits with the same `duskterm.exe` (msvc build): `duskterm-bench-kit-windows.zip`
bundles OpenConsole, as the product does. `duskterm-bench-kit-windows-system.zip` leaves the
files above out and uses the system ConPTY and console host (`conhost.exe`), to compare. With
the default kit you can also run once normally and once with `-ConPty system` (use another
`-Machine` label, such as `laptop-sysconpty`) to compare both on the same machine.

## Run the benchmark

1. Extract the zip to a folder, for example `C:\duskterm-bench`.
2. Close other heavy programs. Plug the laptop in.
3. Open PowerShell in that folder and run, with a label you choose for the machine:

```powershell
powershell -ExecutionPolicy Bypass -File .\run.ps1 -Machine office
```

The full run (Low, Medium, High, Extreme) takes about 15 to 40 minutes. DuskTerm windows
open and close by themselves: do not type in them. To run fewer levels:

```powershell
powershell -ExecutionPolicy Bypass -File .\run.ps1 -Machine office -Levels Low,Medium
```

Other options: `-StartupRuns 10` (more startup launches), `-SkipModules` (skips the
per-module memory pass), `-Exe .\duskterm-hotpath.exe` (the profiling build; it also writes a
`...-hotpath-<level>.json` report per level).

The app uses a `conpty.dll` found next to `duskterm.exe` (the default kit ships one, see
below) instead of the system ConPTY. `-ConPty system` forces the system one for the run (it
sets `DUSKTERM_CONPTY=system`), so the default kit can measure both on the same machine.

If a managed PC blocks scripts even with `-ExecutionPolicy Bypass`, write down the error
message and send it back: that is a result too.

## What it measures

Each level starts DuskTerm fresh, in a private settings folder under `%TEMP%`. Your own
DuskTerm settings are never read or changed. The shell is `cmd.exe`.

| Level | Tabs | Splits | Output (`type` of a file) | Short commands | Scrollback lines | Resizes |
|---|---|---|---|---|---|---|
| Low | 1 | 1 | 10 MB × 3 | 100 | 10,000 | 20 |
| Medium | 5 | 2 | 100 MB × 3 | 300 | 50,000 | 50 |
| High | 20 | 4 | 500 MB × 2 | 1,000 | 100,000 | 100 |
| Extreme | 50 | 8 | 500 MB in 4 panes at once | 2,000 | 200,000 | 200 |

For every level: time to the first prompt, idle memory and CPU at the start and at the end,
time and memory per tab and per split, memory with each module off and on (one at a time),
output throughput and paint times, the time of many short commands, scrollback memory, and a
resize storm. During the output the app also reports what its PTY reader threads got
(`cat_pty_*`: bytes read per second, read sizes, time waiting for the next read, time handing
reads to the terminal, lock wait and parse speed). At the Low level the same file also goes
through the console with no DuskTerm window (`duskterm.exe bench-pty`, `probe_*`): `type` to
`NUL`, `type` through ConPTY, and one bulk write through ConPTY, each with bytes only counted
and with the terminal parse, so a slow console host shows apart from DuskTerm. Each probe also records `probe_<writer>_<sink>_exit_code`; a non-zero or unknown code is a
failure and gives no `*_mb_s` (the failed run stays in `pty_probe`). `type` writes one line per
console call, so the in-app `cat_*` mostly times cmd. Every level therefore also runs a bulk file (at least 100 MB, so the stream dominates) through a
bulk writer (PowerShell, one large write) inside the pane: `cat_bulk_ms` (raw, PowerShell start
included), `cat_bulk_startup_ms` (PowerShell on a 1-byte file: three warm runs after one
discarded), `cat_bulk_throughput_mb_s` (size over `cat_bulk_ms` minus the median startup, so the
stream only), `cat_bulk_paint_ms`, `cat_bulk_pty_*` (the same stage counters as `cat_pty_*`) and
`memory.after_cat_bulk`. When a run minus the startup is under max(50 ms, 10% of the run), or
the window has no PTY samples, there is no `cat_bulk_throughput_mb_s` and the level's
`cat_bulk_note` says why (then `cat_bulk_pty_read_mb_s` is the stream figure). The pane's
PowerShell reports its language mode in a side file; Constrained Language Mode, a non-zero exit,
or fewer than 90% of the bytes read by the pane fails the step with that reason and records no
`cat_bulk_throughput_mb_s`. Separately,
startup to the first prompt: the first launch (cold) and the next ones (warm), each with the
time of every startup phase since the process was created (GPU device, window, configuration,
shell spawn, first frame, first output, prompt painted). During the whole run the machine load
(CPU, RAM, GPU) is sampled once a second.

The result says which ConPTY was used (`conpty.used`: `bundled` or `system`, from the app
itself), what was requested, and whether `conpty.dll` and `OpenConsole.exe` were in the kit
folder, with their file versions, and `conpty.hosts`: the console host processes seen under
DuskTerm (`OpenConsole.exe` for the bundled host, `conhost.exe` for the system one).

Memory is read two ways: from Windows (private bytes and working set of DuskTerm alone, and of
DuskTerm with its shells and console hosts) and from the app itself.

The output files need up to 600 MB free on the `%TEMP%` drive; they are deleted at the end.

## Results

`results\duskterm-bench-<machine>-<date>.json` holds everything: hardware, Windows version,
GPU and renderer (including whether the software renderer WARP was used), the build variant,
every measurement with min, median and p95, failures and the last log lines of each level.
`results\duskterm-bench-<machine>-<date>.txt` is the readable summary.

No personal data is written: no user name, host name or path. The machine label is the
`-Machine` value. Names and paths that could still reach a log line are replaced with
placeholders such as `<user>` and `<home>`. Check the file before sending it if you want.

## Privacy of the instrumented build

`bench-telemetry` is a separate benchmark build, never the normal one. It writes only to the
local files that `run.ps1` names (`DT_TELEMETRY_FILE`); it never opens a network connection
and sends nothing anywhere. Without those variables it records nothing.

## Build on the laptop instead (MSVC)

Needs: Rust from rustup, Visual Studio Build Tools with "Desktop development with C++", and the
Windows SDK (it provides `fxc.exe`, which compiles GPUI's DirectX shaders). From the kit folder,
with a copy of the DuskTerm sources:

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Machine laptop -Source C:\src\DuskTerm -Product
```

It replaces `duskterm.exe` and `build-info.json` in the kit folder and writes
`results\build-<machine>-<date>.json` (tool versions, build time, sizes, or the error). Then run
`run.ps1` as above, so both builds can be compared.

## For developers

- Build both kits on Linux: `cargo xtask win-kit --build xwin --accept-xwin-license
  --system-conpty` (cross-compiles `x86_64-pc-windows-msvc` with cargo-xwin in the Docker image
  of `bench/windows/cross`; add `--hotpath` for `duskterm-hotpath.exe`). It writes
  `dist/duskterm-bench-kit-windows.zip` (bundled) and, with `--system-conpty`,
  `dist/duskterm-bench-kit-windows-system.zip` (plain). `cargo xtask win-package --build xwin
  --accept-xwin-license` writes the product zip `dist/duskterm-windows-x64.zip`
  (`duskterm.exe` without telemetry, plus the bundle). Or package an existing executable:
  `cargo xtask win-kit --exe path\to\duskterm.exe --variant msvc-laptop`. The gnu kit was
  dropped (owner, 2026-11-28); the gnu image stays as the base of the xwin image and for the
  cross check of Windows-only code (`cargo check --target x86_64-pc-windows-gnu`).
- The cargo-xwin image (`bench/windows/cross/xwin.Dockerfile`) builds on the gnu image, so it
  has vkd3d and `GPUI_SHADER_COMPILER=vkd3d-compiler` for the shaders, and llvm-rc for the
  manifest. Running `cargo xwin` downloads Microsoft's CRT and SDK and needs the owner to accept
  their license (`XWIN_ACCEPT_LICENSE=1`, accepted by the owner on 2026-11-25), hence the
  explicit `--accept-xwin-license`.
- The bundle comes from the official `Microsoft.Windows.Console.ConPTY` NuGet
  package, pinned in `xtask/src/winkit.rs` (`CONPTY_VERSION`, `CONPTY_SHA256`), downloaded into
  `target/win-kit` and checked before use. The kit takes the x64 `conpty.dll`
  (`runtimes/win-x64/native`) and `OpenConsole.exe` (`build/native/runtimes/x64`); the package
  declares the MIT license of microsoft/terminal, whose text is
  `bench/windows/conpty/LICENSE-ConPTY.txt`. The binaries are never committed.
- Check a result file: `cargo xtask win-kit check results/duskterm-bench-office-2026-11-26.json`.
- Dry run of the script logic on Linux, with `dryrun/fake-duskterm.ps1` in place of the app:

```sh
docker run --rm -v "$PWD/bench/windows:/kit-src:ro" mcr.microsoft.com/powershell:lts-7.4-ubuntu-22.04 \
  pwsh -NoProfile -Command 'Copy-Item -Recurse /kit-src /tmp/kit; /tmp/kit/run.ps1 -Machine dryrun -DryRun -StartupRuns 3'
```

- The bench driver protocol (one command per line in `DT_BENCH_DRIVER`) is documented in
  `apps/duskterm/src/workspace/bench_driver.rs`, the telemetry lines in
  `apps/duskterm/src/telemetry.rs`.
