# Optimization round, 2026-11-26

Run before closing the pre-benchmark plan, as the owner asked for every phase. Since the last
round (`docs/benchmarks/optimization-2026-11-25.md`) these landed: Pageant and serial work, the
updater, the git plugin installer, the stats bar, tmux and tmux control mode, containers and VM
shells, the AI harness module (detect, install, launch, connect, events, stats items, launch
acceleration), and the rendering fixes (patched GPUI fallback font list, minimum-contrast
exclusion for powerline glyphs).

## Setup

- Release binary (fat LTO) and a `bench-probe` release binary at `eacd362`.
- Memory, CPU, cold start, latency and `cat`: headless `mutter` on the Intel Arc iGPU, 60 Hz,
  scale 1.0 (`spikes/baseline/headless.sh`), virtual monitor 1920×1080 (2560×1440 for latency
  and `cat`). `SHELL=/bin/sh`, cursor blink off, empty config unless stated.
- Per-tab memory: the `duskterm-smoke` container (Xvfb, llvmpipe), real `ctrl+shift+t` keys.
- The owner's desktop was not used.
- Machine load (1-minute average, 16 threads): 1.1 to 4.6 during the measurements; a second
  release build ran during the first memory pass (load up to 4.2) and an outside job raised it to
  7.8 during the hotpath run. Memory figures do not depend on load; CPU, start and `cat` figures
  were taken at load 0.6 to 2.6.

## Results

| Metric | Budget | Now | 2026-11-25 (Phase 7 close) |
|---|---|---:|---:|
| Idle anonymous memory (`Anonymous`, 3 runs) | ≤ 35 MB | 8.14 to 8.20 MiB (8,344 to 8,396 kB) | 8.64 to 8.71 MiB |
| Idle code pages beside it (`Private_Clean`, binary on ext4) | reported | 17.3 MiB with the binary dropped from the page cache, 20.7 MiB fully cached | see below |
| Per tab, empty (20 tabs, 3 runs) | ≤ 6 MB | 0.45 to 0.46 MiB | not measured |
| Per tab, 10k × 200 styled fixture `cat` in each (20 tabs, 3 runs) | ≤ 6 MB | 3.13 to 3.27 MiB | not measured |
| Cold start to the first prompt (10 runs) | ≤ 150 ms | median 48.1 ms, p95 59.1 ms (Alacritty 101.1 ms, p95 203.6 ms) | not measured |
| App work per input, p95 (3 runs × 200 inputs) | ≤ 8 ms | 0.60 to 0.87 ms | 0.88 ms |
| Input to next frame, p95 (upper bound) | none | 31.3 to 32.4 ms (median 22.4 to 23.5 ms) | 32.8 ms |
| Idle CPU, 60 s, default config | ~0% | 0 ticks (0.00%) | 0% |
| `cat` 500 MB, 5 runs alternated | ≤ 1.5× Alacritty | 5.95 s against 5.43 s: 1.10× | 1.18× |
| Release binary | ≤ 60 MB | 50,317,568 bytes | 48,413,472 bytes |
| `cargo deny check` | ok | advisories, bans, licenses, sources ok; 86 duplicate-version warnings | same |

The cold start is the `xtask bench` startup (spawn to the probe's `ready`), with the window at
1960×1000. The per-tab figure is the `Anonymous` growth over 20 new tabs divided by 20.

## Modules on and off

Idle `Anonymous`, three runs each, release binary, threads counted in `/proc/<pid>/task`:

| Config | Anonymous | Threads |
|---|---:|---:|
| Default (the new modules off) | 8,340 to 8,396 kB | 27 |
| `updater` on | 8,368 to 8,400 kB | 27 |
| `tmux` on | 8,360 to 8,384 kB | 27 |
| `docker` (Containers) on | 8,344 to 8,364 kB | 27 |
| `harness` on | 8,344 to 8,372 kB | 27 |
| `stats` on, bar hidden | 8,360 to 8,380 kB | 27 |
| `stats` on, default 4 items | 8,752 to 8,796 kB | 27 |
| `stats` on, 8 items (CPU sparkline, RAM gauge, 6 numbers) | 9,040 to 9,064 kB | 27 |
| `harness` and `stats`, the harness and process items | 8,948 to 9,012 kB | 27 |

A disabled module costs nothing measurable: every module that is off, and every module that is
on but idle (updater, tmux, Containers, harness, the hidden bar), stays within the 50 kB run-to-run
noise of the default and starts no thread. A visible bar costs 0.4 MiB with 4 items and 0.7 MiB
with 8 (its text layout, history and graph elements).

Idle CPU over 60 s (CLK_TCK 100, 6 s after start):

| Config | Ticks in 60 s | CPU |
|---|---:|---:|
| Default | 0 | 0.00% |
| `harness` on | 0 | 0.00% |
| `stats` on, bar hidden | 0 | 0.00% |
| `stats` on, default 4 items, 2 s interval | 8 | 0.13% |
| `stats` on, 8 items with a sparkline and a gauge | 19 | 0.32% |
| `harness` and `stats`, harness and process items | 13 | 0.22% |

The bar's cost is one frame per changed sample. On this GPU that is 0.1 to 0.3%. Under software
rendering (llvmpipe), Tasks 18 and 18b measured 1.1 to 2.9%, because every frame is a full
software repaint of the window; see "Not fixed".

## Code pages

`Private_Clean` counts the binary's file pages that only this process maps, so it depends on the
page cache (fault-around maps more pages of a fully cached file). Measured in one run, the same
config, against the `bench-probe` binary of 2026-11-25 21:34 (34.8 MB):

| Binary | Cache state | `r-xp` (code) | `r--p` (read-only data) | `Private_Clean` | Anonymous |
|---|---|---:|---:|---:|---:|
| `eacd362` release | cached | | | 21,288 kB | 8,404 kB |
| `eacd362` release | dropped first (`POSIX_FADV_DONTNEED`) | 13,296 kB | 4,308 kB | 17,276 kB | 8,396 kB |
| 2026-11-25 evening probe | cached | 12,324 kB | 3,368 kB | 15,352 kB | 8,036 kB |

So the work since yesterday evening added about 2 MiB of resident code pages (1 MiB of code,
0.9 MiB of read-only data) and 0.35 MiB of anonymous memory. The 5.2 MiB `Private_Clean` of the
Phase 7 close was taken in another page-cache state and is not comparable; compare binaries
only within one run, as that report said. A copy of the binary on
tmpfs shows only 0.25 MiB `Private_Clean`, because shared-memory pages are not counted there.

## Hotpath

`hotpath` build (`flow` profile), the container's `cat` of 200,000 lines
(`.superpowers/sdd/2026-11-26-pre-benchmark-realism/hotpath_run.sh`), 12 s:

| Function | Calls | Average | P95 | Total |
|---|---:|---:|---:|---:|
| `Terminal::feed` | 4,816 | 14.55 µs | 37.05 µs | 70.08 ms |
| `element::paint` | 53 | 459.95 µs | 1.13 ms | 24.38 ms |
| `GridShaper::shape` | 1,014 | 8.02 µs | 62.21 µs | 8.13 ms |
| `element::capture` | 53 | 65.94 µs | 180.09 µs | 3.49 ms |

The same shape as in `docs/benchmarks/hotpath.md` (`feed` 12.5 µs, `paint` 486 µs): no new hot
spot. The rendering fixes (fallback font list, powerline contrast exclusion) do not show in the
shaping or paint times.

## Fixes

None. Every budget holds with a wide margin, a disabled module costs nothing, and the hotpath
profile shows no bottleneck with a large gain that a cheap change would remove.

## Not fixed, for the owner

- **The stats bar under software rendering.** With a GPU the bar costs 0.1 to 0.3% CPU. Under
  llvmpipe (a VM or a machine without a GPU driver) each sample repaints the whole window on the
  CPU: 1.1 to 2.9% at the default 2 s interval and about 5.5% at 1 s (Tasks 18 and 18b). GPUI
  draws the whole window each frame, so painting only the bar would need a GPUI change. A cheaper
  option is a longer default interval for graphs, which changes what the bar shows. Left for the
  owner.
- **Code pages at idle.** About 17 MiB of the binary's pages are resident after start (13 MiB of
  code). Fewer would need the startup code grouped in the binary (a link order from a profile),
  not a cheap change. RAM matters more than disk, so this is a candidate for the memory round
  after the product works.
- **Not measured:** tmux control mode with a live session, and a harness under launch
  acceleration. Both cost nothing while unused; their running cost is the tmux client's or the
  harness's own.
- **Not changed, as asked:** the shell spawn order and the initial 120-column PTY size, which
  wait for the owner's decision.
