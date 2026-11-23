# DuskTerm Phase 1 Design: Core Terminal

Status: approved scope from the owner's kickoff and the decisions of 2026-11-23.

## Intent

Deliver the first real DuskTerm: one window, one tab, a local shell, GPU rendering and correct terminal
behavior. **The owner's priority is a working, fluid product, written efficiently.** Full memory
evaluation and optimization come after it works.

## Requirements

### Terminal

- `vte` parser with DuskTerm's own grid (ADR 0002). Target VT220 plus xterm extensions, passing basic `vttest`.
- Unicode, double-width characters, combining marks, emoji and font fallback.
- Compact scrollback, default 10,000 rows, configurable. A row cap is accepted.
- Alternate screen, scroll regions, cursor styles, DEC private modes, device status replies.
- Reflow must preserve the cursor and must not hold a full decoded copy of history.

### Shell integration

- OSC 133 (prompt, command, output, exit code), OSC 7 (cwd), OSC 8 (hyperlinks), OSC 9;4 (progress).
- Installable scripts for bash, zsh, fish and PowerShell, with optional automatic injection.

### Input and clipboard

- Keyboard encoding, mouse reporting, IME composition.
- Selection, copy, paste. Optional copy-on-select and PuTTY-style right-click paste.
- Bracketed paste, with a warning for multi-line paste.

### Rendering

- GPUI (ADR 0001), redraw only on events and damage, no polling. Idle CPU ~0%.
- Embedded JetBrains Mono Nerd Font Mono v3.5.1, four styles, uncompressed, with ligatures.
- Default "dusk" palette: night blue, violet and amber, with WCAG AA text contrast.
- If no GPU driver is available, show a clear error and exit without a panic.

### Runtime

- UI thread separate from PTY I/O, with backpressure, so the UI never freezes during massive output.
- Activity detection and a notification when a process ends.
- `#![forbid(unsafe_code)]` where possible, no `unwrap`/`expect` outside tests, `thiserror` in libraries,
  `anyhow` in the app, `tracing` for logs, no telemetry.

### Budgets

Linux x86_64, release build. Private memory is `Private_Clean + Private_Dirty`.

| Metric | Target |
|---|---|
| Idle private memory, one tab | ≤ 35 MB, may be raised after evaluation |
| Extra private memory, full 10k × 200 history | ≤ 6 MB |
| Cold start to first visible prompt | ≤ 150 ms |
| Input to pixel | ≤ 8 ms app work |
| Idle CPU | ~0% |
| 500 MB `cat` | ≤ 1.5× Alacritty, UI responsive |
| Release binary | ≤ 30 MB |

A missed memory or cold start target is reported, not hidden. It does not block a working product.

## Acceptance

- `duskterm` opens a real shell on Linux Wayland and X11, and daily terminal programs work (`vim`, `less`, `htop`, `tmux`).
- Selection, copy, paste, scrollback, resize and shell integration work.
- `cargo xtask bench` reports the budget metrics, and basic `vttest` results are recorded.
- `ci.yml` and `release.yml` still validate locally.

## Non-goals

Multiple tabs, splits, profiles, settings UI, hotkey configuration, modules, SSH and the mini-site belong
to later phases.

## Approaches

- **Chosen: own grid plus GPUI custom element.** Per ADRs 0001 and 0002.
- Rejected: `alacritty_terminal` (memory), iced (owner chose GPUI), a custom `wgpu` renderer (not needed).

## Left to the builder

Internal data layouts, shaping cache strategy and exact palette values, within the plan's interfaces.
