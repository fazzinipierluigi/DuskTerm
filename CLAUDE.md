# DuskTerm project rules

- Code, identifiers, commits and technical docs are in English. Talk to the owner in Italian.
- Current state: Phases 2 to 6 implemented on `develop` during autonomous work, pending owner review. SSH is in the default build. The window chrome follows Tabby's thin frame. SSH passwords go to the vault when set up, else the system keychain. Owner review of 2026-11-24 is recorded in `docs/AUTONOMOUS-DECISIONS.md` under "Owner decisions". Release 0.1.0, the first release candidate, is being prepared. Autonomous choices: `docs/AUTONOMOUS-DECISIONS.md`. Phase 0 design and owner decisions: `docs/superpowers/specs/2026-11-21-phase-0-design.md`.
- Priority: a working, fluid product first, written efficiently. Full memory optimization comes after.
- The project is DuskTerm and its raccoon mascot is named Dusk.
- License: MIT. Never copy or translate kitty or iTerm2 code (GPL).
- Work on `develop`. `main` receives only stable merges. Release tags are exactly `X.Y.Z` (stable, from `main`) or `X.Y.Z-aN`, `X.Y.Z-bN`, `X.Y.Z-rcN` (pre-releases, from `develop`), with no `v`.
- The official repository is `origin` (https://github.com/fazzinipierluigi/DuskTerm.git, added 2026-11-28). Push only with the owner's explicit OK. History must contain no secrets or personal data.
- Ask before: irreversible on-disk formats, product dependencies over 1 MB or with their own runtime, budget changes.
- Budgets: idle **anonymous memory** (`Anonymous` in `smaps_rollup`) target ≤ 35 MB, with code pages (`Private_Clean`) reported beside it (owner, 2026-11-25: RAM matters, disk much less), per-tab ≤ 6 MB, disabled module ~0, cold start ≤ 150 ms, latency ≤ 8 ms, idle CPU ~0%, 500 MB `cat` within 1.5× Alacritty, binary ≤ 60 MB (raised by the owner on 2026-11-25).
- Before closing every development phase, run an optimization round that looks for bottlenecks with large performance gains, such as the earlier GPU driver issue.
- Retained code: `clippy::pedantic`, no `unwrap`/`expect` outside tests, `thiserror` in libraries, `anyhow` in apps, `tracing`, no telemetry.
- `dt-term` uses its own grid and scrollback on `vte`. Spikes live in `spikes/`, are throwaway and never become product code.
- Disabled modules must cost no threads, allocations or UI.
- Brand assets are in `docs/assets/`. Use `docs/assets/web/` in the README and mini-site.
- Measure frame timing in headless `mutter`, and drive real keys with the Xvfb container in `spikes/baseline/`. Never run benchmarks on the owner's visible desktop without saying so.
