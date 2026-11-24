# Phase 3 benchmark results

Same harness as Phase 2, measured before the final review fixes, which changed no runtime path of a disabled module.

| Metric | Target | DuskTerm | Alacritty 0.17 | Status |
|---|---|---:|---:|---|
| Idle private memory | ≤ 35 MB, raisable | 23.58 MiB | 36.78 MiB | Met |
| Extra private memory, full 10k × 200 history | ≤ 6 MB | 10.80 MiB | 48.51 MiB | **Missed** |
| Idle CPU | ~0% | 0% | 0% | Met |
| `cat` 500 MB | ≤ 1.5× Alacritty | 5.25 s (1.02×) | 5.14 s | Met |
| Release binary | ≤ 30 MB | 28.19 MB | | Met |

A disabled module gets no `activate` call and no thread, and adds at most 120 KiB of RSS. An active 8 MiB control module is the positive check. Real-input UI flows: 38 of 38 pass under Xvfb.
