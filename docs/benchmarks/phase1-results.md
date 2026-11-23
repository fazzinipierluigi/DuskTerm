# Phase 1 benchmark results

Raw data: `results/phase1-linux.json`. At least 10 runs per metric unless noted. Evidence: `measured`, except scale results.
Runtime metrics ran in headless `mutter` at 60 Hz on the Linux reference PC, in a 1960×1000 window. Cold start ran on the GNOME desktop.
The `cat` result was measured after the ASCII fast path. The other runtime metrics were measured just before it.

| Metric | Target | DuskTerm | Alacritty 0.17 | Status |
|---|---|---:|---:|---|
| Idle private memory | ≤ 35 MB, raisable | 46.27 MiB | 44.63 MiB | **Missed** |
| Extra private memory, full 10k × 200 history | ≤ 6 MB | 10.67 MiB | 48.49 MiB | **Missed** |
| Cold start, median / p95 | ≤ 150 ms | 233 / 661 ms | 111 / 134 ms (shell started) | **Missed** |
| App work per input, p95 (lower bound) | ≤ 8 ms | 0.64 ms | not instrumented | Met as lower bound |
| Input to next frame callback, p95 (upper bound) | none | 33.91 ms | not instrumented | Includes vsync |
| Idle CPU, median / p95 | ~0% | 0.25% / 0.50% | 0.00% | **Slightly above** |
| `cat` 500 MB | ≤ 1.5× Alacritty | 5.94 s (1.10×) | 5.41 s | Met |
| Frame gap during `cat`, p95 / max | UI responsive | 18.10 / 21.56 ms | not instrumented | Met |
| Release binary | ≤ 30 MB | 26.43 MB | | Met |

Scale comparison, `approximated` with Xvfb and lavapipe: idle private memory is 111.47 MiB at scale 1.0 and 126.72 MiB at scale 2.0.

End-to-end input-to-pixel latency needs capture hardware and is `unverified`.
