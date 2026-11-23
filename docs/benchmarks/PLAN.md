# Phase 0 Measurement Plan

## Evidence labels

- `measured`: run on the named physical machine with `cargo xtask bench` or a committed script.
- `approximated`: run on a substitute, such as the Windows office profile.
- `unverified`: not run. No conclusion may depend on it.

## Machines

| Machine | Role | Label |
|---|---|---|
| Linux dev PC: Arch, GNOME Wayland, Intel Arc iGPU (`i915`/`xe` as recorded), 16 threads, 30 GB, 2560×1440 at 59.95 Hz | Absolute budgets | `measured` |
| Personal Windows PC | Ratios against Tabby and Alacritty | `measured`, ratios only |
| Personal Windows PC, 4 logical threads, WARP | Office profile | `approximated` |
| Office Windows PC | Target only. **Nothing runs there** | none |
| macOS | Not built in Phase 0 | `unverified` |

## Standard scene

Window 1280×800, scale 1.0, one bundled monospace font at 12 pt, one local shell tab,
10,000 lines of scrollback. Scale 2.0 is reported as a secondary scene.

## Metrics

| Metric | Method | Budget | Stage 1 stop |
|---|---|---|---|
| Idle RSS | `VmRSS` of the terminal tree, excluding shell children, after 2 s settle | ≤ 35 MB | > 44 MB |
| PSS, GPU memory | Reported next to RSS. Never gates | none | none |
| Per-tab RSS | Delta with a full 10k × 200 varied styled fixture | ≤ 6 MB | none |
| Cold start | Spawn to `ready` probe event | ≤ 150 ms | > 200 ms |
| App-internal latency | `input` event to next `frame` submission, excluding vsync wait | p95 ≤ 8 ms | p95 > 8 ms |
| End-to-end latency | Needs capture hardware | ≤ 8 ms | `unverified` |
| Idle CPU | CPU time over 30 s with blinking cursor | ~0% | none |
| Throughput | Time to `cat` 500 MB of text, with UI responsiveness probe | ≤ 1.5× Alacritty | > 2× Alacritty |
| Binary size | Stripped release binary | ≤ 30 MB | none |

Stop thresholds gate on the Linux machine only. On the office profile the only gate is
"does not start or is unusable".

## Method

- At least 10 runs per metric. Report n, median, p95, min and max.
- A run that crashes, times out or writes a malformed probe invalidates the whole result.
- Every result records commit, CPU, kernel, GPU driver, session, compositor, refresh rate and scale.
- Probe format, one JSON object per line in `$DT_PROBE_FILE`:
  `{"event":"ready"|"input"|"frame","t_ns":u64,"id":u64?}`.
- Terminals without probe support signal `ready` from the shell they launch. Their cold
  start therefore means "shell started", not "first pixel", and must be labeled so.
- Tabby baselines run as an isolated instance with a temporary `--user-data-dir` and
  `TABBY_CONFIG_DIRECTORY`. They must never attach to or change the owner's Tabby.

## Commands

```sh
export DT_DISPLAY_REFRESH_HZ=59.95 DT_DISPLAY_SCALE=1.0
cargo xtask bench --target <name> --cmd '<command>' --runs 10 --out results/<name>.json
```
