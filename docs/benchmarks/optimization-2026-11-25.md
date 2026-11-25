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
