# ADR 0001: GUI framework

Status: **Proposed.** The owner selected GPUI for Stage 2 on 2026-11-23. Final approval of this ADR is pending. Date: 2026-11-23.

## Context

DuskTerm needs a native GPU UI with Tabby-like tabs, splits, settings and palette, within strict
memory and latency budgets. The candidates were GPUI 0.2.2 and iced 0.14.

## Options and measurements

Linux reference machine, 10 runs, medians unless noted. Evidence: `measured`.

| Metric | iced | GPUI | Alacritty |
|---|---:|---:|---:|
| `VmRSS` | 269.4 MiB | 120.7 MiB | 270.2 MiB |
| Anonymous RSS (`RssAnon`) | 21.8 MiB | 9.2 MiB | 29.4 MiB |
| GPU resident memory | 77.5 MiB | 110.3 MiB | 35.0 MiB |
| Cold start | 243 ms | 210 ms | 103 ms (shell started) |
| `cat` 500 MB | 1.34× | 1.42× | reference |
| Start without Vulkan | Yes | **No** | not tested |

Both candidates crossed Stage 1 stop thresholds. The owner reviewed the numbers and selected GPUI.

GPUI Stage 2, four live panes with 500 MB `cat` in an isolated compositor:

- App work per input: 1.39 ms median, 3.38 ms p95. This is a lower bound and excludes GPU submission.
- Frame gap: 18.44 ms p95, 23.71 ms maximum, on a 60 Hz output.
- Anonymous RSS: 9.39 MiB idle.

## Decision

Proposed: use **GPUI** with Apache-2.0 crates only. iced is no longer developed, by owner decision.

## Consequences

- Lowest anonymous memory of the tested options, and smooth multi-pane rendering under load.
- The 35 MB budget is unmet under `VmRSS`, and cold start misses 150 ms. Both remain open in `docs/RISKS.md`.
- With no Vulkan driver, GPUI panics on Linux. The product must fail clearly. Lavapipe started in 10 of 10 runs.
- GPUI has no accessibility layer, layer-shell or global hotkey support.
- Windows builds require a Windows host. Windows, WARP, IME and macOS remain `unverified`.

Data: `docs/benchmarks/stage1-results.md`, `docs/benchmarks/stage2-matrix.md`.
