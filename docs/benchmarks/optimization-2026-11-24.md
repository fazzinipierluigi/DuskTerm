# Optimization round, 2026-11-24

Run before the next development phase, as the owner asked. Headless `mutter` at 2560×1440, 60 Hz, window 1960×1000, Intel Arc iGPU. The Phase 4 binary (`d3ed8f2`) was measured again in the same session for comparison.

## Results

| Metric | Target | Phase 4 binary, same session | Now | Alacritty 0.17 |
|---|---|---:|---:|---:|
| Idle private memory | ≤ 35 MB | 25.33 MiB | 27.68 MiB | 38.9 to 67.4 MiB (noisy) |
| Extra private memory, full history | ≤ 6 MB | 10.82 MiB | 11.02 MiB | 48.55 MiB |
| Idle CPU | ~0% | 0% | 0% | 0% |
| `cat` 500 MB | ≤ 1.5× Alacritty | 5.74 s | 5.84 s (1.09×) | 5.35 s |
| Input to next frame, p95 (upper bound) | none | | 23.5 ms | |
| Release binary, default | ≤ 35 MB | 28.26 MB (no SSH) | 32.97 MB (SSH, vault, import) | |

The `cat` run overlapped a short build, so its 1.09× is slightly pessimistic.

## Binary size: 34.19 MB → 32.97 MB

- The Tabby import called `oo7` directly. Release builds do not share generic code across crates, so a second copy of the D-Bus stack was compiled in (1.3 MB). The import now reaches the keychain through GPUI (patch 6) in a headless app.
- Vault and sync moved to the RustCrypto releases `russh` already ships (20 KB). GPUI's `oo7` keeps the older generation, so most duplicates stay.
- The full `regex` crate comes from GPUI's `gpui_util` and stays.

## Idle memory: where the 2.3 MiB went

Per-mapping measurement (`target/idle/idle.py`, `segments.py`, not committed):

| Region | Phase 4 | Now |
|---|---:|---:|
| Binary code pages resident (clean, file-backed) | 10.15 MiB | 11.53 MiB |
| Binary read-only data resident (clean) | 3.00 MiB | 3.27 MiB |
| Relocated data (dirty) | 0.75 MiB | 0.84 MiB |
| Heap | 3.71 MiB | 3.85 MiB |
| Anonymous | 2.26 MiB | 2.30 MiB |
| Vulkan driver | 4.52 MiB | 4.52 MiB |

Almost all of the growth is clean pages of the executable. Linux counts them as private because no other process maps the file, but they are reclaimable and shared between instances. They grow with code size because the kernel maps neighbouring cached pages on each fault. Allocated memory grew by about 0.2 MiB. There is no leak.

## Candidates for a later round

- Report dirty private memory next to the current metric: it is the part that cannot be reclaimed (about 12 MiB now).
- Experiment with `madvise(MADV_RANDOM)` on the executable mapping to limit fault-around, measured before keeping it.
- Keep binary size down: every MB of code costs about 0.5 MiB of resident clean pages at idle.
