# Phase 1 benchmark results

Raw data: `results/phase1-linux.json`. Values before the performance pass: `results/phase1-before-optimization.json`.
At least 10 runs per metric. Evidence: `measured`, except scale results.
Runtime metrics ran in headless `mutter` at 60 Hz on the Linux reference PC, in a 1960×1000 window. Cold start ran on the GNOME desktop.

| Metric | Target | DuskTerm | Alacritty 0.17 | Status |
|---|---|---:|---:|---|
| Idle private memory | ≤ 35 MB, raisable | 25.17 MiB | 36.77 MiB | Met |
| Extra private memory, full 10k × 200 history | ≤ 6 MB | 11.84 MiB | 48.46 MiB | **Missed** |
| Cold start, median / p95 | ≤ 150 ms | 90 / 131 ms | 113 / 125 ms (shell started) | Met |
| App work per input, p95 (lower bound) | ≤ 8 ms | 0.44 ms | not instrumented | Met as lower bound |
| Input to next frame callback, p95 (upper bound) | none | 32.21 ms | not instrumented | Includes vsync |
| Idle CPU, median / p95 | ~0% | 0.00% / 0.00% | 0.00% | Met |
| `cat` 500 MB | ≤ 1.5× Alacritty | 5.11 s (1.02×) | 5.01 s | Met |
| Frame gap during `cat`, p95 / max | UI responsive | 18.42 / 29.35 ms | not instrumented | Met |
| Release binary | ≤ 30 MB | 26.71 MB | | Met |

GPU resident memory is reported separately: 110.3 MiB for DuskTerm and 27.2 MiB for Alacritty.

Scale comparison, `approximated` with Xvfb and lavapipe: idle private memory is 94.27 MiB at scale 1.0 and 109.45 MiB at scale 2.0.

The on-demand frame loop applies to Wayland. X11 keeps GPUI's refresh timer. End-to-end input-to-pixel latency needs capture hardware and is `unverified`.
