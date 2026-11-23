# DuskTerm project rules

- Code, identifiers, commits and technical docs are in English. Talk to the owner in Italian.
- Current state: Phase 0. Design: `docs/superpowers/specs/2026-11-21-phase-0-design.md`. Do not start Phase 1 before ADR approval.
- License: MIT. Never copy or translate kitty or iTerm2 code (GPL).
- Work on `develop`. `main` receives only stable merges. Release tags are exactly `X.Y.Z`, with no `v`.
- No remote or push until the owner creates the official public repository. History must contain no secrets or personal data.
- Ask before: irreversible on-disk formats, product dependencies over 1 MB or with their own runtime, budget changes.
- Budgets: idle RSS ≤ 35 MB, per-tab ≤ 6 MB, disabled module ~0, cold start ≤ 150 ms, latency ≤ 8 ms, idle CPU ~0%, 500 MB `cat` within 1.5× Alacritty, binary ≤ 30 MB.
- Retained code: `clippy::pedantic`, no `unwrap`/`expect` outside tests, `thiserror` in libraries, `anyhow` in apps, `tracing`, no telemetry.
- `dt-term` uses its own grid and scrollback on `vte`. Spikes live in `spikes/`, are throwaway and never become product code.
- Disabled modules must cost no threads, allocations or UI.
- Brand assets are in `docs/assets/`. Use `docs/assets/web/` in the README and mini-site.
