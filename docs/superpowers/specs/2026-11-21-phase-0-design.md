# DuskTerm Phase 0 Design

Status: **approved by the owner on 2026-11-23, project on hold.** Phase 0 execution
has not started: no repository, workspace, spike, ADR or workflow exists yet. The
next step on resume is the implementation plan. Date: 2026-11-21.

## 1. Intent

DuskTerm is a modular desktop terminal emulator in Rust. It targets the UI and
features of Tabby (MIT, Electron/Angular) with far less memory and better
responsiveness. Modules that are off must cost no runtime memory.

Phase 0 produces the evidence for the foundational technical choices. It ends
with a review by the owner. **No Phase 1 product code is written until the owner
approves the ADRs.**

Priorities, in order: measurable efficiency, real modularity, Tabby parity plus
extensions (AI assistant, GitHub Gist config sync, Tabby import, updater).

Project language: code, identifiers, commits and technical docs in English.
Communication with the owner in Italian.

## 2. Goals

Phase 0 delivers, in this order:

1. Initialized repository: Cargo workspace skeleton, base CI, root `CLAUDE.md`,
   and `docs/PARITY.md` seeded from the kickoff feature list and verified against
   the Tabby source.
2. A detailed Phase 0 measurement plan: what, how, on which machines.
3. Spike results and ADRs:
   - `docs/adr/0001-gui-framework.md`
   - `docs/adr/0002-terminal-core-and-rendering.md`
   - `docs/adr/0003-wasm-runtime.md`
   - `docs/adr/0004-module-api.md`
4. Draft `ci.yml` and `release.yml`, including the tag validation job. They are
   verified locally only (§5, Repository): the Linux jobs run in Docker through
   `act`, and the validation logic runs against a local bare repository. They are
   not proven on GitHub until the owner creates the official repository.
5. Open questions and main risks with mitigations: IME/Wayland, Quake mode on
   Wayland, agent forwarding on Windows, Tabby vault format, Windows signing for
   the office PC. Includes the "DuskTerm" name availability report (crates.io,
   GitHub, package stores, domains).

Then stop and wait for approval.

## 3. Non-goals

- Phase 1 or later product features.
- Final mascot or icon artwork.
- Publishing anything: no GitHub repository or remote, no push, no releases, no
  site deploy, no package registry names.
- Benchmarks on the office PC (see §5).

## 4. Anti-goals

Phase 0 fails, even if it produces a build, if:

- A framework is chosen on numbers that cannot be reproduced with `xtask bench`.
- Numbers from the powerful Windows PC are presented as absolute Windows results.
- A budget is relaxed without the owner's approval.
- Spike code silently becomes product code. Spikes are throwaway.

## 5. Constraints

### Performance budgets (kickoff §3)

Linux x86_64, release build, 1 window, 10,000 lines of scrollback:

| Metric | Budget |
|---|---|
| Idle RSS, core only, 1 local shell tab | ≤ 35 MB |
| Incremental RSS per extra tab (10k lines × 200 columns full) | ≤ 6 MB |
| Incremental RSS of a disabled module | ~0 |
| Cold start to first visible prompt | ≤ 150 ms |
| Input to pixel latency | ≤ 1 frame (≤ 8 ms at 120 Hz) |
| Idle CPU, blinking cursor | ~0%, event/damage driven |
| `cat` of 500 MB text | within 1.5× Alacritty, UI stays responsive |
| Full release binary, no WASM runtime | ≤ 30 MB |

### Machines

| Machine | Role | Use in Phase 0 |
|---|---|---|
| Linux dev PC: Arch, GNOME Wayland, Intel Arc iGPU, 16 threads, 30 GB | Reference for absolute budgets | All measurements |
| Personal Windows PC, much more powerful than the office PC | Comparative only | Owner runs one bench command. Report ratios against Tabby and Alacritty |
| Office Windows PC: Intel i7 (model unknown), 16 GB, integrated GPU only | **Target to protect** | **Nothing may run there.** The owner installs DuskTerm only when it is ready |
| macOS | No machine available | Not built in Phase 0. Marked unverified in ADRs |

Assumption: the office PC is used locally, not through Remote Desktop.

### Office profile

The office PC is approximated on the personal Windows PC:

- 4 logical threads through CPU affinity.
- WARP software rendering as the lower bound. It is harsher than a real iGPU.
- Report RSS **and** GPU shared memory, because an integrated GPU uses system RAM.

This profile is an approximation and must be labeled as such in every result.

### Measurement honesty

- Hosted CI has no real GPU and is noisy. CI gates use stable metrics:
  instruction counts, allocations, headless RSS, binary size.
- Real latency is measured only on physical machines. Report app-internal latency
  (input event to frame submitted) separately from end-to-end latency. Without
  capture hardware, end-to-end latency is reported as not measured.
- Every number records commit, machine, OS, driver, compositor, display refresh
  rate and scale.

### Owner confirmation required

Ask before: irreversible on-disk format choices, adding heavy dependencies to the
product (more than 1 MB of binary or with their own runtime), and budget changes.
GPUI, iced, wasmtime and wasmi are pre-approved **inside `spikes/` only**.

### Repository

Phase 0 uses a **local git repository only**. The owner decided not to create a
GitHub repository now and will later create the official **public** one. Do not
add a remote or push. Workflows keep `<owner>/<repo>` configurable. Because the
repository will become public, history must never contain secrets, personal data
or the `reference/tabby` clone.

Windows artifacts are cross-compiled on Linux when the framework allows it.
Otherwise the bench bundle includes build instructions for the Windows PC. The
owner transfers the bundle manually.

### Engineering rules that apply to retained code

`xtask`, CI and the workspace skeleton follow these rules: `clippy::pedantic` with
justified exceptions, no `unwrap`/`expect` outside tests, `thiserror` in libraries,
`anyhow` in apps, `#![forbid(unsafe_code)]` where possible, `tracing` for logs, no
telemetry. Spikes are exempt.

### Git and release rules

- Work on `develop`. `main` receives only stable merges from `develop`.
- Tags are exactly `X.Y.Z`, matching `^[0-9]+\.[0-9]+\.[0-9]+$`, with no `v` prefix
  or suffix.
- The workspace version must equal the tag.
- `release.yml` validates first: tag format, tagged commit is an ancestor of
  `origin/main`, `Cargo.toml` version matches, CI is green on that commit.
- Actions are pinned to a SHA with minimal per-job permissions.

## 6. Approaches considered

**A. Two-stage spike (chosen by the owner).** Both frameworks run the same minimal
test. Those that pass build the full prototype.

**B. Full prototype for both from the start.** Richest comparison, including IME
and accessibility, at about twice the cost, even if one framework already misses
a budget.

A was chosen because it exposes the largest risk first: whether 35 MB is reachable
once GPU drivers are loaded. Its trade-off is that a framework stopped at Stage 1
has no IME or complex UI data.

## 7. GUI spike design

Candidates: GPUI (with `gpui-component`) and iced. GPUI is preferred if it meets
the budgets. Check current maintenance and license of each crate.

### Stage 1: minimal test

Each candidate implements the same app: one window, the same shared spike grid
driven by the `vte` parser (§11), a real PTY through `portable-pty`, and
damage-driven redraw.

Measure on Linux and in the office profile: idle RSS, GPU shared memory where
available, cold start, app-internal input latency, idle CPU, 500 MB `cat`
throughput, UI responsiveness during `cat`, and start with no usable GPU.

A framework **stops at Stage 1** only if it clearly fails one of these:

| Check | Stop threshold |
|---|---|
| Idle RSS on Linux | > 44 MB (budget + 25%) |
| Cold start on Linux | > 200 ms |
| App-internal latency, p95 | > 8 ms |
| `cat` throughput | > 2× Alacritty |
| Start with WARP or software rendering | Does not start or is unusable |

The thresholds are provisional engineering calls. Passing them does not mean the
final budget is met. **Before discarding a framework, show the owner the numbers.**

If **both** fail, stop and bring the owner the numbers and an alternative, such as
a custom `wgpu` renderer with our own UI. Do not change the budgets.

### Stage 2: full prototype

Survivors build the same prototype: tab bar, nested 2×2 split with four live
terminals, settings page with forms and lists, command palette.

Additionally evaluate: Linux X11 and Wayland, Windows, macOS build status, IME,
accessibility, frameless and Quake-style window, and smoothness with massive `cat`
in one pane.

ADR 0001 must state which results are measured, approximated or unverified.

## 8. Other spikes

- **Terminal core and rendering (ADR 0002):** custom grid on `vte`, compact
  scrollback prototype at 10k × 200 on the three fixtures (§10), reflow on resize,
  wide characters, combining marks, hyperlinks, search and selection across history,
  glyph atlas, damage tracking, ligatures and fallback through `cosmic-text` or
  `swash`. Use stock `alacritty_terminal` as the behavior and memory baseline.
  Report which `vttest` and `esctest` areas the prototype covers.
- **WASM runtime (ADR 0003):** wasmtime (component model, WIT) against wasmi. Measure
  runtime RSS, instantiation time and call overhead. The runtime must load only
  when an external plugin is enabled.
- **Module API (ADR 0004):** refine `ModuleManifest`, `Module`, `ActiveModule` and
  `ModuleContext`. Static manifests, activation events, hot enable/disable. Prove
  with a sample module that a disabled module has no `activate` call, no task or
  thread, and RSS delta within noise.

## 9. Repository layout for Phase 0

```
crates/            # skeleton crates only, per kickoff §4.1
apps/duskterm/     # minimal placeholder binary
xtask/             # bench command
spikes/            # throwaway, excluded from the workspace
docs/adr/  docs/PARITY.md  docs/superpowers/
.github/workflows/ # ci.yml, release.yml
reference/tabby    # local clone, git-ignored, never committed
```

The kickoff's crate list omits `vault` and `updater` modules that its feature list
requires. Add both under `crates/modules/`.

## 10. Measurement and decision rules (builder's calls, for owner review)

- **RSS gate:** plain `VmRSS` of the DuskTerm process, excluding the shell child.
  PSS and GPU memory are always reported next to it but do not gate.
- **Standard scene:** 1280×800 window, scale 1.0, one bundled monospace font at
  12 pt. Also report scale 2.0.
- **Stop thresholds (§7)** gate on the Linux reference machine only. The office
  profile gates only on "does not start or is unusable". Its other numbers are
  reported, because WARP is deliberately harsher than a real iGPU.
- **App-internal latency** runs from input event to frame submission and excludes
  vsync wait. The 8 ms limit is fixed. Record the display refresh rate.
- **Scrollback test content:** three fixtures at 10k × 200: repetitive logs, varied
  ASCII with SGR styling, and mixed Unicode. The budget is judged on the varied
  styled fixture.
- **Windows Stage 2:** a manually transferred bundle with scripted metrics plus a
  short owner-run checklist for IME, accessibility, frameless window and smoothness.
  Anything not run is unverified.
- **Framework decision after Stage 2:** final budgets, Linux X11/Wayland, Windows,
  IME and software-rendering fallback are hard requirements. Accessibility depth and
  Quake mode on Wayland may be deferred with a recorded risk. GPUI wins ties. Any
  mixed result goes to the owner in ADR 0001 with a recommendation.

## 11. Terminal grid decision

Measured: `alacritty_terminal` 0.26.0 has `size_of::<Cell>() == 24` and
`size_of::<Row<Cell>>() == 32`. A full 10k × 200 history therefore needs about
**46 MiB** before allocator overhead, against a **6 MB** per-tab budget (about 3.15
bytes per cell). The stock grid cannot meet this budget when scrollback is full.

**Owner decision:** DuskTerm uses its **own grid and scrollback**, and keeps only
the `vte` parser. This supersedes the kickoff's `alacritty_terminal` wrapper for
`dt-term` (§4.1, §4.4). Parser code is still not rewritten. ADR 0002 records the
trade-off: grid semantics, reflow, selection, search and VT compatibility become
our code and our test burden. History stays in RAM and is never written to disk.

## 12. Left to the builder

- Exact benchmark harness internals and statistics, with at least 10 runs per metric.
- How to force WARP and CPU affinity on Windows.
- Installing measurement tools without changing the owner's system packages:
  prefer a project-local `cargo install --root` and containers.
- Pinning exact crate versions.
- Which Tabby commit to use as reference. Record it in `PARITY.md`.

## 13. Additional owner directives (2026-11-23)

- **Nerd Fonts:** DuskTerm must integrate [Nerd Fonts](https://www.nerdfonts.com/)
  natively, so icons render without the user installing a font. **The owner chose
  JetBrains Mono Nerd Font** and approved embedding it.
  - Builder's call, for owner review: embed the four
    `JetBrainsMonoNerdFontMono` styles (Regular, Bold, Italic, BoldItalic) from
    Nerd Fonts v3.5.1. The `Mono` family keeps icons in one cell, which suits the
    grid, and it retains ligatures.
  - Measured size: 10,303,912 bytes raw, or 5,133,798 bytes with `zstd -19`.
  - Default: embed the files uncompressed, so unused pages stay out of RAM through
    demand paging. Compression saves about 5 MB of binary, but each style used then
    costs about 2.5 MB of decompressed heap. ADR 0002 must measure both options.
  - The raw fonts take about one third of the 30 MB binary budget. Track this in
    `cargo-bloat` and the binary size gate.
  - Ship `OFL.txt` and the copyright notice with every package. The fonts stay under
    SIL OFL 1.1 and DuskTerm stays MIT.
- **AI module:** take inspiration from
  [iTerm2 AI Chat](https://iterm2.com/documentation-ai-chat.html). Study it before
  the Phase 6 design. The security requirements in kickoff §8.1 remain binding.
- **Everything else and optimization:** take inspiration from
  [kitty](https://sw.kovidgoyal.net/kitty/). Study its rendering, performance and
  terminal features for ADR 0002 and the benchmarks.
- **License:** DuskTerm is **MIT**. Every dependency and bundled asset must be
  compatible with distributing DuskTerm under MIT, enforced with `cargo-deny`.
- **License boundary:** kitty is GPL-3.0 and iTerm2 is GPL-2.0. Reuse ideas, behavior
  and public protocols only. **Never copy or translate their code.**

## 14. Owner decision after GUI Stage 1 (2026-11-23)

**The owner selected GPUI** after reviewing `docs/benchmarks/stage1-results.md`, overriding
the Stage 1 stop thresholds. iced is no longer developed, and Stage 2 runs on GPUI only.

- The budgets are unchanged. The owner has not yet chosen how the 35 MB RAM budget is
  counted, so results keep reporting `VmRSS`, private memory, PSS and GPU memory.
- GPUI did not start without Vulkan on Linux. The software-rendering requirement remains
  open and must be verified on Linux and Windows, then recorded in ADR 0001 and the risks.

## 15. Brand assets (2026-11-23)

The owner supplied the final icon and mascot, superseding the kickoff's placeholder:

- Sources: `docs/assets/icon.png` (1024×1024) and `docs/assets/macotte.png` (1376×768), both with transparency.
- Web versions: `docs/assets/web/icon-192.png` and `docs/assets/web/mascot-720.webp`.
- The README shows both. **The mini-site must show both** when `site/` is created, using the web versions
  to respect the 200 KB page budget.
- `xtask icons` must generate platform icons from `docs/assets/icon.png`. The kickoff's SVG source is not available.

## 16. Owner decisions closing Phase 0 (2026-11-23)

- **Name:** the project stays **DuskTerm** despite the existing `dusk-song/duskterm`. The mascot is named **Dusk**.
- **RAM:** the budget counts **private memory only**. 35 MB remains the target, and the owner accepts raising it if needed.
- **Priority:** first a working, fluid product, written with care for efficiency. Full memory evaluation and optimization follow.
- **Scrollback:** a row cap is accepted. Narrowing a full history may evict the oldest rows.
- **History:** local git history was rewritten to remove local paths.
- ADRs 0001-0004 are accepted, and Phase 1 may start.

## Appendix A. Kickoff workspace layout

```
crates/
  dt-core/ dt-term/ dt-pty/ dt-render/ dt-ui/ dt-config/ dt-secrets/
  dt-module-api/ dt-plugin-wasm/
  modules/
    ssh/ sftp/ telnet/ serial/ zmodem/ quake/ linkifier/ quick-cmds/ save-output/
    highlight/ title-control/ workspaces/ background/ docker/ search-web/
    auto-sudo/ ai/ mcp-server/ sync-gist/ tabby-import/ vault/ updater/
apps/duskterm/
xtask/
```

## Appendix B. Kickoff module API draft

```rust
pub struct ModuleManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub depends_on: &'static [&'static str],
    pub activation: &'static [Activation], // OnStartup, OnCommand(..), OnProfileType(..), OnSetting(..)
    pub default_enabled: bool,
    pub settings_schema: Option<fn() -> SettingsSchema>,
}

pub trait Module: Send + Sync + 'static {
    fn manifest(&self) -> &'static ModuleManifest;
    fn activate(&self, cx: &mut ModuleContext) -> anyhow::Result<Box<dyn ActiveModule>>;
}

pub trait ActiveModule: Send {
    fn deactivate(self: Box<Self>, cx: &mut ModuleContext); // releases all tasks, buffers, UI
}
```

`ModuleContext` extension points: commands and palette, hotkeys, tab types, profile
providers, settings pages, context menu and toolbar items, terminal decorators,
output hooks, profile selector sources, typed event bus.

## Appendix C. PARITY.md seed

**Core:** tabs on any side (reorder, color, rename); unlimited nested splits with
keyboard navigation; tab and layout restore; profile selector and command palette;
custom shell profiles; configurable multi-chord hotkeys; UI themes, color schemes,
fonts, ligatures, opacity and blur; settings for Appearance, Color scheme, Terminal,
Hotkeys, Profiles and connections, Window, Vault, Modules/Plugins, Config file.

**Modules:** quake, ssh, sftp, zmodem, telnet, serial, vault, linkifier, quick-cmds,
save-output, highlight, title-control, workspaces, background, docker, search-web,
auto-sudo, mcp-server. **New:** ai, sync-gist, tabby-import, updater.
