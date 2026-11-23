# Phase 1 decisions and deferred items

## Decisions made during execution

Each line states the decision, the reason, and the cost if it is wrong.

- **Task 1:** commit the four OFL font files under assets/fonts — cargo build then works offline and reproducibly — costs about 10 MB of repository size.
- **Task 2:** live cells store colors inline in a 16-byte Copy cell instead of an intern table — simpler and faster, with compression only in history — costs a few hundred KiB for the visible grid.
- **Task 3:** reflow_peak_is_bounded measures VmHWM in a child process instead of a counting allocator — the workspace forbids unsafe code, including in tests — RSS peak is slightly noisier.
- **Task 5:** PTY input uses an unbounded channel with a 16 MiB byte cap instead of a bounded slot queue — the UI thread must never block on a stalled child — input beyond 16 MiB is dropped with a warning.
- **Task 8:** rely on GPUI's line layout cache instead of a second shaped-row cache, and paint wide and combining cells as separate segments — forced cell width would otherwise misalign them — ligatures across a wide character are not possible.
- **Task 9:** smoke test runs on Xvfb with lavapipe in an Arch container instead of headless mutter — it allows real key injection and screenshots without touching the owner's desktop — Wayland input is not covered by this test.
- **Task 9:** desktop notifications use notify-send on Linux only — no new dependency — Windows and macOS notifications remain to do.
- **Task 10:** added CC0-1.0 and NCSA to the license allowlist — used by hexf-parse, tiny-keccak and libfuzzer-sys, all permissive and compatible with distributing under MIT — none expected.
- **Task 10:** memory, cold start and idle CPU misses are reported and not chased now — the owner prioritized a working, fluid product — they remain open in RISKS.md.
- **Task 10:** DECCOLM stays unsupported — resizing the window on application request is undesirable — vttest 132-column screens fail.
- **Final:** when a resize would evict the cursor row, the cursor stays on screen and rows that no longer fit below it are dropped — later output must never overwrite the wrong line — text below the cursor can be lost on a shrinking resize.
- **Final:** hidden-window notifications use a 250 ms one-shot watchdog after each wake — clearing the wake on every event floods the UI thread — the path is unit-tested but not verified with a really hidden window.
- **Final:** default working directory is the launch directory, except `/`, which falls back to HOME — desktop launchers often start in `/` — none expected.

## Deferred minor review findings

- Entering the alternate screen while scrolled up keeps showing history.
- `CSI M` at row 0 pushes the deleted line into scrollback.
- `/etc/bash.bashrc` is sourced twice on systems where bash already reads it with `--rcfile`.
- zsh themes that set `PS1` in a later `precmd` drop the OSC 133 B mark.
- The zsh script has no `emulate -L zsh`, so `ksh_arrays` produces a wrong OSC 7 path.
- SGR inverse under reverse video can render foreground on foreground.
- Trailing underlined or struck spaces are not drawn.
- Focus reporting and application keypad modes are stored but not used yet.
- Shell scripts are rewritten non-atomically, and fall back to a predictable temp path without `HOME`.
