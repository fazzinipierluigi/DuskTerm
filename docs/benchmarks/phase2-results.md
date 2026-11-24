# Phase 2 benchmark results

Same harness as Phase 1: headless `mutter` at 60 Hz, 1960×1000 window, at least 10 runs per metric, with an isolated config directory. The benchmark window runs one pane through the full workspace UI, with the tab bar visible.

| Metric | Target | DuskTerm | Alacritty 0.17 | Status |
|---|---|---:|---:|---|
| Idle private memory | ≤ 35 MB, raisable | 23.26 MiB | 36.80 MiB | Met |
| Extra private memory, full 10k × 200 history | ≤ 6 MB | 10.83 MiB | 49.30 MiB | **Missed** |
| Idle CPU | ~0% | 0% | 0% | Met |
| `cat` 500 MB | ≤ 1.5× Alacritty | 5.22 s (1.02×) | 5.14 s | Met |
| Frame gap during `cat`, p95 / max | UI responsive | 18.38 / 29.47 ms | not instrumented | Met |
| App work per input, p95 (lower bound) | ≤ 8 ms | 0.71 ms | not instrumented | Met as lower bound |
| Input to next frame callback, p95 (upper bound) | none | 32.11 ms | not instrumented | Includes vsync |
| Release binary | ≤ 30 MB | 28.04 MB | | Met |

Cold start was not measured again in Phase 2, because the desktop run would use the owner's visible session. A restored session starts one shell per saved pane, so its startup grows with the number of panes.

Real-input UI flows: 34 of 34 pass under Xvfb. They do not cover Wayland keyboard input, real IME, Windows or macOS.
