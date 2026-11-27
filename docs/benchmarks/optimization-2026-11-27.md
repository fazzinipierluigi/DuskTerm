# Optimization round, 2026-11-27

Run before closing the owner review round, as the owner asked for every phase. Since the last
round (`docs/benchmarks/optimization-2026-11-26.md`) these landed: the reflow when a resize
settles, the theme corrections (system theme, coordinated schemes, status colors), the in-app
theme editor and Tabby's 222 px settings sidebar, tmux control tabs restored from the session
and coalesced heavy output, and the window work area, second instance, Windows job object and
Windows named pipe for harness events.

## Setup

- Release binary (fat LTO) and a `bench-probe` release twin at `9696f47`.
- Memory, CPU, cold start, latency and `cat`: headless `mutter` on the Intel Arc iGPU, 60 Hz,
  scale 1.0 (`spikes/baseline/headless.sh`), virtual monitor 1920×1080 (2560×1440 for latency
  and `cat`). `SHELL=/bin/sh`, cursor blink off (`version = 2`, `cursor_blink = false`), a
  scratch configuration directory per case.
- Per-tab memory, the theme editor and the settle count: the `duskterm-smoke` container (Xvfb,
  llvmpipe), real keys through `xdotool`. The settle count and the hotpath profile use a
  `hotpath` build (`flow` profile).
- The owner's desktop was not used.
- Machine load (1-minute average, 16 threads) is noted with each figure. It stayed between 0.1
  and 3.6 for the timing measurements. An outside `cargo build` raised it to 8.5 from 18:40;
  only the drag reflow and hotpath runs fell in that window, and their call counts do not depend
  on load (their times do, see below).

## Results

| Metric | Budget | Now | 2026-11-26 |
|---|---|---:|---:|
| Idle anonymous memory (`Anonymous`, 3 runs, load 1.4 to 3.6) | ≤ 35 MB | 8.14 to 8.18 MiB (8,336 to 8,376 kB) | 8.14 to 8.20 MiB |
| Idle code pages beside it (`Private_Clean`, binary dropped from the page cache, 3 runs) | reported | 20.6 MiB (21,044 to 21,136 kB), of which the binary's own 16.8 MiB | 17.3 MiB (binary only, see below) |
| Per tab, empty (20 tabs, 3 runs) | ≤ 6 MB | 0.48 to 0.49 MiB (488 to 505 kB) | 0.45 to 0.46 MiB |
| Per tab, 10k × 200 styled fixture `cat` in each (20 tabs, 3 runs) | ≤ 6 MB | 3.23 to 3.26 MiB | 3.13 to 3.27 MiB |
| Cold start, `-e` as last round (10 runs, load 0.2 to 1.3) | ≤ 150 ms | median 41.0 ms, p95 65.4 ms (Alacritty 94.7 ms, p95 219.2 ms) | median 48.1 ms, p95 59.1 ms |
| Cold start, `session.toml` with one tab and a 1600×900 window table (10 runs, load 0.3) | ≤ 150 ms | median 46.9 ms, p95 64.0 ms | not measured |
| App work per input, p95 (3 runs × 200 inputs, load 0.3) | ≤ 8 ms | 0.58 to 0.67 ms | 0.60 to 0.87 ms |
| Input to next frame, p95 (upper bound) | none | 22.7 to 32.7 ms (median 21.5 to 25.1 ms) | 31.3 to 32.4 ms |
| Idle CPU, 60 s, default config (load 3.3 to 1.3) | ~0% | 0 ticks (0.00%) | 0 ticks |
| Idle CPU, 60 s, `mcp-server` on (load 1.2 to 0.5) | ~0% | 0 ticks (0.00%) | not measured |
| `cat` 500 MB, 5 runs alternated (load 1.9 to 2.3) | ≤ 1.5× Alacritty | 5.31 s against 5.14 s: 1.03× | 1.10× |
| Release binary | ≤ 60 MB | 50,558,864 bytes | 50,317,568 bytes |
| `cargo deny check` | ok | advisories, bans, licenses, sources ok; 86 duplicate-version warnings | same |

The cold start is the `xtask bench` startup (spawn to the probe's `ready`). The per-tab figure
is the `Anonymous` growth over 20 new tabs divided by 20.

## Cold start with a session file

The window memory and the tmux restore now read `session.toml` at start, so the start was
measured with and without one (probe twin, no `-e`, no `DT_PROBE_WINDOW`, 10 runs each, load
0.2 to 0.5):

| Case | Median | p95 | `Anonymous` |
|---|---:|---:|---:|
| No session file (one new tab) | 45.0 to 48.2 ms | 49.7 to 94.0 ms | 8,356 to 8,364 kB |
| Session file, one tab, no window table | 44.7 to 51.0 ms | 49.9 to 57.8 ms | 8,348 to 8,360 kB |
| Session file, one tab, window 1600×900 | 46.9 ms | 64.0 ms | 8,442 kB |
| Session file, one tab, window 1960×1000 (wider than the 1920 monitor) | 58.2 to 58.9 ms | 71.1 to 77.7 ms | 8,864 to 8,874 kB |

Reading the session and restoring its tab costs nothing measurable. A stored window that does
not fit the monitor costs about 13 ms: the probe file shows one more frame and a second size,
then a frame 110 ms later, which is the settle delay running out before the grid takes the final
size (see "Not fixed"). The extra 0.5 MiB there is the larger window, not the session: the `-e`
runs at 1960×1000 use the same 8.8 MiB.

## New paths

**Settle on release.** `hotpath` build, a 10k × 200 styled fixture in the scrollback, then a
one-second drag (60 `xdotool windowsize` steps 16 ms apart, 1200×800 down to 905×593):

| Run | `Terminal::resize` calls | Total |
|---|---:|---:|
| No drag (startup only) | 1 | 0.07 ms |
| Drag | 3 (startup + 2) | 107.9 ms (load 8) |

A drag reflows twice, not 60 times: once at the first step (a size change after a quiet period
applies at once, so a maximize is instant) and once on release. Each reflow of this scrollback
took about 54 ms in the container under load 8, with a thin-LTO build on a CPU shared with
llvmpipe; `resize_settle.rs` quotes 7 ms for 10,000 lines on the host.

**Theme editor.** Flow binary in the container, Settings > Window > Custom theme > Customize,
3 runs, `Anonymous`:

| Step | Run 1 | Run 2 | Run 3 |
|---|---:|---:|---:|
| Idle | 38,160 kB | 28,472 kB | 28,184 kB |
| Settings open on Window | 67,372 kB | 58,488 kB | 56,284 kB |
| Theme editor open | 67,444 kB | 58,716 kB | 56,624 kB |
| Theme editor closed | 67,444 kB | 58,716 kB | 56,332 kB |

The editor adds 0.07 to 0.33 MiB while open, and closing it gives back up to 0.29 MiB. Idle CPU
over 30 s is 3 to 5 ticks with it open and 4 to 6 with it closed (0.1 to 0.2%, the same for both
under llvmpipe): an open editor costs nothing while idle. The Settings tab itself adds 28 to
30 MiB under llvmpipe; see "Not fixed".

**MCP server, pipe and socket.** Release binary, headless, idle, 3 runs, threads counted in
`/proc/<pid>/task`:

| Config | `Anonymous` | Threads |
|---|---:|---:|
| Default (`mcp-server` off) | 8,336 to 8,376 kB | 27 |
| `mcp-server` on | 8,368 to 8,388 kB | 28 (`mcp-server` listener) |
| `harness` on | 8,344 to 8,364 kB | 27 |

With the module off there is no listener thread, no socket and no allocation within the noise.
On, the listener costs one thread and nothing measurable in memory or CPU (0 ticks in 60 s).
The Windows named pipe follows the same `sync_mcp` path (no thread unless the module is on); it
was not measured, as nothing runs on Windows here.

## Code pages

Measured with the binary dropped from the page cache first (`POSIX_FADV_DONTNEED`), per
mapping:

| Mapping | `Private_Clean` now | 2026-11-26 |
|---|---:|---:|
| `duskterm` `r-xp` (code) | 12,816 kB | 13,296 kB |
| `duskterm` `r--p` (read-only data) | 4,344 kB | 4,308 kB |
| `libvulkan_intel.so` (both) | 3,896 kB | not split out |

The binary's own resident pages went down by 0.43 MiB. The total grew because the Intel Vulkan
driver is now mapped by this process alone: nothing else on the machine had it loaded, so its
pages count as private. That is page-cache and sharing state, not DuskTerm.

## Hotpath

`hotpath` build (`flow` profile), the container's `cat` of 200,000 lines as last round, 12 s,
load 6 to 7:

| Function | Calls | Average | P95 | Total |
|---|---:|---:|---:|---:|
| `Terminal::feed` | 5,587 | 16.68 µs | 12.97 µs | 93.18 ms |
| `element::paint` | 30 | 694.17 µs | 3.32 ms | 20.83 ms |
| `GridShaper::shape` | 394 | 24.15 µs | 70.14 µs | 9.52 ms |
| `element::capture` | 30 | 75.30 µs | 214.40 µs | 2.26 ms |

The same shape as last round (`feed` 14.55 µs, `paint` 460 µs over 53 frames). Paint ran 30
frames instead of 53 for the same output, which is the coalescing of heavy output. The higher
totals follow the machine load (6 to 7 against 1 to 3), not a new hot spot.

## Fixes

None. Every budget holds with a wide margin, a disabled module costs nothing, and none of the
findings below is a cheap change with a large gain.

## Not fixed, for the owner

- **Two reflows per drag.** The first step of a drag applies at once, by design, so a maximize or
  a split does not wait 100 ms; the release applies the second. Making a drag cost one reflow
  would delay every single resize by the settle delay. Left as it is unless the owner prefers
  the other trade.
- **A stored window larger than the monitor.** It starts one frame later and the grid reaches its
  final size 110 ms after start, when the settle delay runs out, because the compositor's fit
  arrives as a second size right after the first. Only a session saved on a larger monitor hits
  it. A fix would apply sizes at once until the first frame is shown; small, but it touches the
  settle logic that the owner just reviewed, so it is left for the owner.
- **The Settings tab under software rendering.** Opening Settings adds 28 to 30 MiB of anonymous
  memory in the llvmpipe container, where the idle app already uses 28 MiB against 8.2 MiB on the
  GPU. Most of it is likely llvmpipe's own buffers for a page with much text, but it could not be
  measured on the GPU here: headless `mutter` takes no synthetic keys, and its Xwayland had no
  input device for `xdotool`. A candidate for the memory round, measured on a real GPU session.
- **Not measured:** the Windows job object and named pipe (Windows only), and a live tmux control
  session restored at start (it costs what the tmux client costs).
