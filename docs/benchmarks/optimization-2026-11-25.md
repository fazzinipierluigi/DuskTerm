# Optimization round, 2026-11-25

Run before closing the Tabby settings and connections plans, as the owner asked for every phase.
Headless `mutter` at 2560×1440, 60 Hz, window 1960×1000, Intel Arc iGPU. Release binary at
`833d7bf` (settings pages, fonts, i18n, AI chat). The owner's desktop was not used.

## Results

| Metric | Target | 2026-11-24 | Now |
|---|---|---:|---:|
| Idle private memory | ≤ 35 MB | 27.68 MiB | 26.12 MiB |
| `cat` 500 MB | ≤ 1.5× Alacritty | 5.84 s (1.09×) | 5.15 s (0.91×; Alacritty 5.64 s, 5 runs each, alternated) |
| Release binary (CI gate: ≤ 35,000,000 bytes) | ≤ 35 MB | 34.53 MB (start of the night) | 34.41 MB (34,405,880 bytes) with AI, HTTP/TLS, fonts and i18n added |
| Real-key flows | all pass | 51 UI, 53 SSH, 7 Telnet/serial | 188 checks in 8 flows: phase2 52, settings 25, i18n 3, profiles 33, SSH 53, connections 8, ZMODEM 9, AI 5 |

## The large win: fat LTO

Release builds switched from thin LTO with 4 codegen units to fat LTO with one unit. For the
same code the binary went from 36.68 MB to 32.96 MB (−3.7 MB, −10%). Sizes here are decimal megabytes, as the CI gate counts them. Resident clean code pages
follow code size, so idle memory dropped too (−1.56 MiB) despite the new features. Release builds
take longer; a `flow` profile keeps quick builds for local Docker flows.

## Where the new size went

- `ureq` with `rustls` and `ring` (both were already in the tree through `russh` and GPUI) and the
  platform verifier: the HTTP/TLS client the owner approved.
- `zip` with the pure-Rust inflater for Nerd Fonts downloads.
- Tabby's Italian catalog (40 KB of text, parsed only when the language is not English).

## Not measured this round

- Cold start and input latency: unchanged code paths; the next round should rerun them.
- Fonts other than the embedded one are shaped by GPUI's text system. Throughput with such a font
  was not measured and may be slower than the embedded font's own shaper.

## End of the night (07:30)

Same headless setup, the 03:00 binary and the final one measured in the same run from ext4:
30.36 MiB and 31.21 MiB. The night's later features cost 0.85 MiB, almost all of it code pages of
the binary; heap and anonymous memory did not change.

**Measurement caveat.** The absolute idle value moves between 26 and 31 MiB for the same binary:
`Private_Clean` counts the binary's file pages this process alone maps, and how many of them are
resident depends on the page cache (a freshly copied binary is fully cached, so fault-around maps
more pages). A binary on tmpfs reads even higher. Compare binaries only within one run. A steadier
metric would count anonymous memory separately from code pages; left for the owner to decide,
since it changes how the budget is read.

Final release binary: 34,824,040 bytes, under the CI gate of 35,000,000 after building crates off
the hot path for size. All 16 real-key flows pass on it (see the morning report).

## WASM plugin host (afternoon of 2026-11-25)

Release binary with wasmtime 51 and the component model: 48,347,968 bytes (budget 60 MB; it
was 34.8 MB without). Idle anonymous memory, three runs each, same headless setup:

| Case | Anonymous memory |
|---|---:|
| No plugin enabled (the engine is never created) | 9.11 MiB |
| The `hello` example plugin enabled and loaded | 9.11 MiB |

The 0.4 MiB over the morning's 8.7 MiB comes from the features added since (MCP server,
prompts, start page), not from wasmtime, which allocates nothing until a plugin is on.
