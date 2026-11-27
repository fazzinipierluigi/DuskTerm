# Windows round (2026-11-28)

First real Windows run, on the owner's personal notebook (Windows 11 Pro 26200, i7-9750H, GTX 1050 +
UHD 630 hybrid, 1080p), with the kits built at `5127bf9` (gnu and msvc-xwin). Results (private, never
commit): `.private/benchmark_results/duskterm-bench{,-xwin}-Personal-Notebook-2026-11-27.{json,txt}` and a
screenshot. Findings:

- Every "resize storm" step crashes the app on both builds: `DirectX device lost detected:
  HRESULT(0x887A0020)` (DXGI driver internal error) after "Failed to resize swap chain", then a panic at
  `vendor/gpui/src/platform/windows/directx_renderer.rs:190:63` / `:330:58`.
- `cat` throughput is about 1 MB/s (10 MB in 10.5 s; 500 MB times out after 900 s) with CPU at 9–19 %, so
  something waits, not computes. 16 KiB per 60 Hz frame is 0.98 MB/s.
- Startup to prompt: cold 1.3–1.9 s, warm median 620–640 ms (budget 150 ms; Linux 41 ms).
- Idle private memory 59 MiB (budget 35 MB Anonymous on Linux; Windows "private" counts differently).

Rules: CLAUDE.md applies. Windows code must pass the cross check in `duskterm-wincross-gnu` (clean the
affected crates in the shared target volume first: it has held stale artifacts). Use Wine where it can
prove something and say plainly what only the owner's laptop can prove. Every task adds the telemetry the
next kit run needs to confirm the fix. Verify: `.superpowers/sdd/2026-11-26-pre-benchmark-realism/verify.sh`.

### Task 1: Survive DirectX device loss and resize storms

- [ ] Step 1: Root cause from the code and the logs: why ResizeBuffers/Present fail under a resize storm on a hybrid GPU (adapter choice, buffers still referenced, resize every event instead of per frame), and why the renderer panics instead of recovering.
- [ ] Step 2: Failing tests (fault injection in the renderer: Present/ResizeBuffers return DEVICE_REMOVED/DRIVER_INTERNAL_ERROR → device and swap chain recreated, no panic, next frame draws).
- [ ] Step 3: Implement: recover from device loss (recreate device, swap chain, atlases), never unwrap on DXGI results, resize the swap chain at most once per frame to the latest size, prefer the adapter the window's monitor is on unless the user forces one.
- [ ] Step 4: Run the tests, the Windows cross check, Wine where possible; add device-lost/recovery counters to bench telemetry.
- [ ] Step 5: Commit `fix(windows): recover from DirectX device loss and coalesce swap chain resizes`.

### Task 2: Windows output throughput

- [ ] Step 1: Root cause: trace the ConPTY output path (reader thread, buffer size, channel, backpressure, wake-ups, bench `cat` command in `bench/windows/run.ps1`) and find what limits it to about one buffer per frame; compare with the Linux path that reaches 100 MB/s.
- [ ] Step 2: Failing test that reproduces the limit without Windows where possible (same reader/backpressure code with a fake ConPTY pipe), plus a Wine measurement.
- [ ] Step 3: Implement (large reads, parse off the UI thread or in bounded batches, no per-chunk frame wait).
- [ ] Step 4: Run tests, Windows cross check, Wine `type` of a 100 MB file before/after; add throughput telemetry per stage.
- [ ] Step 5: Commit `perf(windows): read ConPTY output without waiting for frames`.

### Task 3: Windows startup time

- [ ] Step 1: Add phase timestamps to bench telemetry (process start, config, fonts, DirectX device, first frame, ConPTY spawn, shell first output, prompt painted) and read the code for anything slow on Windows only (DirectWrite system font enumeration, shader compilation at runtime, synchronous ConPTY spawn on the UI thread, adapter enumeration).
- [ ] Step 2: Fix the clear ones (cache or defer font enumeration, spawn the shell in parallel with the first frame, precompiled shaders in both variants), with tests where possible.
- [ ] Step 3: Windows cross check, Wine timing where meaningful.
- [ ] Step 4: Commit `perf(windows): faster start to first prompt`.

### Task 4: Kits and owner check

- [ ] Step 1: Merge, verify, rebuild both kits (gnu and msvc-xwin) with the new telemetry.
- [ ] Step 2: Report to the owner in Italian with what to look at on the laptop.
