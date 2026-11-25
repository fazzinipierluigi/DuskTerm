# Kickoff reconciliation

The owner's kickoff is the base specification. **A later explicit owner decision overrides it.** Where
neither decides, the executor chooses and records the choice in `docs/AUTONOMOUS-DECISIONS.md`.

## Superseded by owner decisions

| Kickoff | Current decision |
|---|---|
| §4.1, §4.4: `dt-term` wraps `alacritty_terminal` | Own grid and scrollback on `vte` |
| §3: idle budget counts RSS | Anonymous memory (2026-11-25; private memory before), with 35 MB as a target that may be raised |
| §1, §9: budgets are hard requirements for Phase 1 | A working, fluid product first, then full memory optimization |
| §4.5: GPUI or iced by measured budgets | GPUI, chosen by the owner. iced is dropped |
| §11: verify the name before publishing | Conflict found with `dusk-song/duskterm`. The owner keeps DuskTerm |
| §11: placeholder art, design pending | Final icon and mascot supplied in `docs/assets/`. The mascot is named Dusk |
| §6: no font requirement | JetBrains Mono Nerd Font embedded natively |
| §8.1: no UX reference | AI module inspired by iTerm2 AI Chat |
| §7: no general reference | Rendering and optimization inspired by kitty, with no GPL code copied |
| Not specified | License is MIT |
| §12: repository on GitHub | Local git only until the owner creates the official public repository |
| §2: stop for approval at milestones | Overnight autonomy granted on 2026-11-24, with a morning report |

## Still open for the owner

| Kickoff | Current state | Needed |
|---|---|---|
| §11: assets in `assets/brand/`, SVG source | Owner placed PNG files in `docs/assets/`. No SVG exists | Keep this location? Will an SVG be supplied? |
| §2: confirm on-disk formats and heavy dependencies | Autonomy conflicts with this rule | Review each entry in `docs/AUTONOMOUS-DECISIONS.md` |
| §3: CI fails on regressions over 10% | Only the binary budget is gated | Confirm which metrics can gate on hosted runners |
| §3: latency ≤ 8 ms input to pixel | Only app work is measured | Capture hardware, or accept app-work latency |
| §4.5: `gpui-component` | Not used so far | Decide during UI work |
| New: GPUI is vendored with patches | Needed for startup, idle CPU, memory and ligatures | Accept the maintenance cost |

## Acceptance that needs the owner

These cannot be completed alone and will be prepared and tested with fixtures or local servers:

- Phase 5: importing the owner's real Tabby config, and sync between two real machines with a real Gist.
- Phase 6: a real AI provider key.
- Phase 8: the public repository, signing keys, the first tagged release and the live site.
- Windows and macOS runtime verification.
