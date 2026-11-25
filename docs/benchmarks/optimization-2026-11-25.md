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

## Phase 7 close (evening of 2026-11-25)

Run before closing the plan for the SSH gaps and the rest of Phase 7. Same headless `mutter`
setup (2560×1440, 60 Hz, Intel Arc iGPU) for memory, CPU, latency and `cat`; real-key flows in
the `duskterm-smoke` container (Xvfb, llvmpipe). Release binary with `313ec62`. The owner's desktop
was not used. Another project held the machine between load 100 and 260 for much of the evening:
Docker left containers in "Created" for minutes, and those runs were repeated.

### Results

| Metric | Budget | Now | Earlier |
|---|---|---:|---:|
| Idle anonymous memory (`Anonymous`, 3 runs) | ≤ 35 MB | 8.64 to 8.71 MiB | 9.11 MiB (WASM host, afternoon) |
| Idle code pages beside it (`Private_Clean`) | reported | 5.16 to 5.19 MiB | |
| Idle CPU (5 runs of 10 s) | ~0% | 0% | 0% |
| `cat` 500 MB, 5 runs alternated | ≤ 1.5× Alacritty | 6.84 s against 5.79 s: 1.18× | 0.91× (morning) |
| Input to next frame, p95 (upper bound) | none | 32.8 ms (median 23.2 ms) | 23.5 ms (2026-11-24) |
| App work per input, p95 (lower bound) | ≤ 8 ms | 0.88 ms | |
| Release binary | ≤ 60 MB | 48,413,472 bytes | 48,347,968 bytes (WASM host) |
| `cargo deny check` | ok | advisories, bans, licenses, sources ok; 86 duplicate-version warnings | same |
| Real-key flows | all pass | see "Flows" below | |

Not measured this round: cold start (`xtask bench` needs 10 runs, and the machine stayed at load
200 or more until the end of the evening, which makes start times meaningless) and the per-tab
memory budget.

The `cat` ratio rose from 0.91× in the morning to 1.18×. Alacritty took 5.79 s, as in the morning
(5.64 s), and DuskTerm 6.84 s against 5.15 s. The run began at load 7 and overlapped other
projects' builds, so part of it may be noise; an A/B run against the morning's binary waits
for a quiet machine (see the end of this section).

### The large win: the configuration hot reload never stopped

`notify` reports opening a file by default (`EventKindMask::ACCESS_OPEN` is in its default
mask, in 8.x and 9.x). The hot reload watches the configuration directory and, on any event for
`config.toml`, waits 120 ms and reads the file again. That read is itself an open event, so a
single outside read of the file started a reload loop that never ended: a `grep` in a flow, a
backup tool, an editor opening the file, or the Config file page, which reads it to show it.

Each reload calls `Settings::sync`, which redraws the settings tab. Measured with a temporary
frame timer in the vendored GPUI (`draw` and `present` around `Window::draw`, not committed):

| Case (container, llvmpipe) | Frames in 5 s | CPU ticks in 5 s |
|---|---:|---:|
| Settings open after one `cat config.toml`, before | 40 to 49 | 144 to 175 |
| Same, after the fix | 9 to 10 (cursor blink) | 29 to 89 |

| Case (headless mutter, terminal tab, window not focused) | Bytes read in 5 s | CPU ticks in 5 s |
|---|---:|---:|
| Idle, after one `cat config.toml`, before | about 2,600 in every 5 s window, without end | 1 to 3 |
| Same, after the fix | 0 | 0 |

So on the terminal the loop cost a reload about eight times a second and a little CPU (the
idle-CPU budget is about 0%), but with the settings tab open it meant a full redraw about eight
times a second. On llvmpipe in a quiet container one frame of a settings page took 5 to 50 ms
(`draw` 1 to 7 ms, `present` 4 to 135 ms; Color scheme `draw` 13 to 28 ms), many times more on
the loaded machine. With the loop running, a key sent right after the previous one waited 0.4 to
1.1 s (Profiles 0.7 s, Color scheme 1.1 s, Hotkeys 0.7 s), so keys a flow sent were handled
late, and later the more the machine was loaded. The fixed sleeps of
`settings_ui.sh` then read the dump or the config file too early. This is why the flow failed at
random under load "since the preview and module pages": those pages made each redraw slower,
while the reload loop was there since hot reload was added. The SFTP edit watcher had the same
loop (one read of the local copy every 300 ms while an edit was open).

Fix (`313ec62`): both watchers use `crate::file_watch::writes_only`, which watches creations,
removals, renames, writes and close-after-write, never reads. A unit test reads the watched file
and expects no event, then writes it and expects one; it fails with `notify`'s default mask.

### Flow scripts

- `phase2_ui.sh` reached Window → Tabs location with seven Downs. The quake task added the
  Docking rows above it, so the flow changed the wrong row and six checks failed (this was
  a deterministic break, not load). It now moves until the dump names the row.
- `settings_ui.sh` and `phase2_ui.sh` wait for the dump to show each Tab or Down before sending
  the next key, instead of a fixed sleep, so keys can no longer pile up and overshoot a section.

### Flows

All 24 real-key flows (every `spikes/baseline/*_ui.sh`, `phase4_ssh.sh`, `connections.sh`) on the
`b763454` binary at load 15 to 40: 21 passed. `i18n_ui` (1 of 3), `phase2_ui` (48 of 54) and
`profiles_ui` (23 of 36) failed. With the fixed binary, these three and `settings_ui` passed at
load about 15: 3, 54, 36 and 26 checks. Under load 200 to 260 with the machine swapping (90%
I/O wait, from another project's links): `settings_ui` with the fixed binary but the old script
passed 21 of 26; with the script of `8ed3618` it passed 26 of 26, and `i18n_ui` 3 of 3. The fix
only changes file watching, so the other 20 flows' results on `b763454` stand.

### Proposal, not done: the Color scheme list

The Color scheme page builds every scheme row with its 16 swatches on each frame: about 190 rows
and 4,000 elements. Its `Window::draw` takes 13 to 28 ms on llvmpipe, against about 1 ms for the
other pages, and probably several ms on a real GPU, over the 8 ms latency budget while that page
is open (typing in its search box, hovering rows). A `uniform_list` for the rows, or one painted
canvas for the swatches of a row, would cut it by an order of magnitude. Not done in this round:
the list scrolls with the whole page today, as Tabby's, and a separate scrolling list changes the
layout, so it needs the owner's eye.

### Still to run on a quiet machine

- The A/B `cat` run: `ab_cat.py` (in the local, ignored `.superpowers/sdd/2026-11-25-ssh-gaps-and-phase7/task12-scripts/`) alternates the morning's probe binary
  (`b999b2d`), this evening's and Alacritty in one headless session. It waited for the load to
  fall under 30, which did not happen this evening.
- Cold start, with `phase1.py`'s `cold_start` (10 runs each) in headless `mutter`.
