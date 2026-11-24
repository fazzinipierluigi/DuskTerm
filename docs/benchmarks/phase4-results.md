# Phase 4 benchmark results

Same harness as Phase 3, on the default build, measured before the security fixes in `fd536af`. Those fixes touch only the connection code paths, which the default benchmark does not run.

| Metric | Target | DuskTerm | Alacritty 0.17 | Status |
|---|---|---:|---:|---|
| Idle private memory | ≤ 35 MB, raisable | 23.63 MiB | 45.18 MiB | Met |
| Extra private memory, full 10k × 200 history | ≤ 6 MB | 10.84 MiB | 48.52 MiB | **Missed** |
| Idle CPU | ~0% | 0% | 0% | Met |
| `cat` 500 MB | ≤ 1.5× Alacritty | 5.40 s (1.06×) | 5.08 s | Met |
| Release binary, default | ≤ 30 MB | 28.26 MB | | Met |
| Release binary, with `ssh` | ≤ 30 MB | 31.73 MB | | **Missed, feature off by default** |

Alacritty idle memory was higher in this run than in earlier ones (45.18 against about 36.8 MiB), so that comparison is noisy.

Real-input flows under Xvfb: 38 of 38 for the UI and 8 of 8 for SSH against a local test server. No real SSH server, serial device or Telnet host was used.
