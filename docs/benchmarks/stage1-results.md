# GUI Stage 1 results (Linux reference machine)

Status: **paused for owner decision.** Both frameworks cross at least one stop threshold, so
the design requires showing the owner the numbers before Stage 2. Raw data:
`results/stage1-linux.json`. Evidence label: `measured`, 10 runs unless noted.

| Metric (median unless noted) | Stop threshold | iced 0.14 | GPUI 0.2.2 | Alacritty 0.17 |
|---|---|---:|---:|---:|
| `VmRSS` | > 44 MB | **269.4 MiB** | **120.7 MiB** | 270.2 MiB |
| Private anonymous RSS | none | 21.8 MiB | 9.2 MiB | 29.4 MiB |
| File-backed RSS | none | 246.6 MiB | 111.5 MiB | 239.8 MiB |
| PSS | none | 227.0 MiB | 108.0 MiB | 219.8 MiB |
| GPU resident memory | none | 77.5 MiB | 110.3 MiB | 35.0 MiB |
| Cold start | > 200 ms | **243 ms** | **210 ms** | 103 ms (shell started) |
| Internal latency, p95 (200 and 184 samples) | > 8 ms | **16.8 ms** | **17.5 ms** | not instrumented |
| Idle CPU | none | 0.03% | 0.67% | 0.00% |
| `cat` 500 MB | > 2× Alacritty | 7.11 s (1.34×) | 7.55 s (1.42×) | 5.31 s |
| Input latency during `cat`, p95 | none | 3,236 ms | 2,231 ms | not instrumented |
| Start without Vulkan | must start | yes, software fallback | **no, exit 101** | not tested |

## Reading the numbers

- **`VmRSS` is dominated by shared driver libraries.** On this machine the GL path maps NVIDIA,
  LLVM and Mesa libraries. Alacritty, the reference for an efficient terminal, measures 270 MiB,
  so a 35 MB `VmRSS` budget is not reachable by a typical GPU-accelerated terminal here.
- **The latency probe probably includes vsync wait.** Values cluster below one 59.95 Hz frame
  (16.7 ms) plus work. The design excludes vsync wait, so these values must not be read as a
  confirmed budget failure until the probe is fixed. Not yet verified.
- **The UI stalls for seconds during massive output in both spikes.** Because both share the PTY
  reader and terminal lock, the shared spike code is the first suspect. Not yet verified.
- **GPUI has no software path in this test.** Lavapipe is not installed, so GPUI on a software
  Vulkan driver is `unverified`. iced falls back to `tiny-skia`.
- Windows and the office profile have not been measured.
