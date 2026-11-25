# Autonomous work report, 2026-11-25

Second night of autonomous work, on `develop`, no push. 45 commits. Every
choice, with reason, alternative and cost to reverse, is in `docs/AUTONOMOUS-DECISIONS.md` under
"Owner decisions (2026-11-25)", "Second night (2026-11-25)" and "Phase 7 work (2026-11-25)".
Measurements: `docs/benchmarks/optimization-2026-11-25.md`. Feature status: `docs/PARITY.md`.

## Done tonight

| Area | What works now |
|---|---|
| Plans | Both plans of 2026-11-24 closed (Tabby settings and profiles; connections UI), and the older finished plans marked closed |
| Tabby settings | Every page in Tabby's order: Application (Language, Import from Tabby), Appearance (font picker, fallback font), Profiles, Terminal (bold as bright, bracketed paste, paste transforms, word separators, bell, auto-open, link key), Color scheme (mode, 256-color palette, dark and light lists), Config sync, Hotkeys (Tabby's chip table, key sequences), Plugins, SSH (warn on close), Vault, Window (opacity, blur), Config file (file view, syntax check, defaults), plus DuskTerm's AI page. Rows DuskTerm cannot support yet are shown disabled with the reason |
| Fonts | The embedded font, every Nerd Fonts family (downloaded and checked when chosen; real download tested) and installed monospaced fonts |
| Italian | The interface uses Tabby's own Italian catalog, so the words match your Tabby. Language: Automatic, English, Italiano |
| Your Tabby config | Read locally only, never committed. Imported now: `language`, `enableWelcomeTab`, `recoverTabs`, `terminal.font`, `profileDefaults`, `forwardedPorts`, `clickableLinks.modifier`, the Terminal page keys, and Tabby's line editing keys work (Ctrl-Left/Right, Ctrl-Backspace...). Import can run from Settings, Application, with a preview |
| AI assistant | Module, off by default. Anthropic, OpenAI-compatible (Ollama, LM Studio, OpenRouter) and Gemini; chat panel; every command waits for an approval card; audit log; marker fallback on shells without integration. Flows pass against a scripted server, with and without shell integration |
| Config sync | Private GitHub Gist, end-to-end encrypted: token, passphrase, Sync now, automatic and periodic sync with backoff |
| SSH | Local, Remote and Dynamic (SOCKS5) port forwarding with the editor's Ports page; keyboard-interactive login with the saved password |
| Phase 7 modules | Clickable links (on), search the selection on the web, save a pane's output, Docker containers, title control, highlight rules, workspaces |
| Small items | Tab colors (Tabby's menu), window opacity and blur, word separators, Tabby Default schemes built in, bugs found and fixed while testing (unreadable profile tree text, settings keyboard row on a heading) |
| Optimization | Fat LTO: 3.7 MB smaller binary for the same code. Crates off the hot path built for size, so the binary stays under 35 MB. `cat` 500 MB 0.91× Alacritty. Idle memory under 35 MiB; see Verification for the caveat |

## Verification

On the final release binary (`b999b2d`, 34,824,040 bytes, CI gate 35,000,000):

- `cargo deny` (licenses, bans, sources): ok, with only duplicate-version warnings. Advisories
  were not checked: the container ran offline.
- Strict check before every commit: fmt, clippy pedantic with default and minimal features, all
  workspace tests.
- All 16 real-key flows pass, 213 checks: phase2_ui 52, settings_ui 26, i18n_ui 3,
  profiles_ui 33, phase4_ssh 53, connections 8, zmodem_ui 9, ai_ui 5, ai_marker_ui 5,
  links_ui 3, extras_ui 2, docker_ui 2, highlight_ui 1, workspaces_ui 4, import_ui 6,
  tab_color_ui 1. phase2_ui and settings_ui first failed while another session's builds held the
  machine at load 200 to 260; they passed once the load dropped. One real race in the settings
  flow (reading the dump while it is rewritten) is fixed in `b999b2d`.
- Idle memory: 31.21 MiB for the final binary against 30.36 MiB for the 03:00 one in the same run
  (+0.85 MiB, all code pages). The absolute value moves between 26 and 31 MiB with the page cache
  state, so my 26.12 MiB at 03:00 is the best case. Details and a proposal for a steadier metric in
  `docs/benchmarks/optimization-2026-11-25.md`.
- Binary size: at 06:00 the binary was 35,169,000 bytes, over the CI gate. I had compared sizes in
  MiB all night while the gate counts bytes. Fixed by building network, TLS, AI, sync, import
  and font crates for size (`878c35b`): 176 KB to spare, which is tight.

Not verified: a real AI provider (your choice for tonight), the sync page end to end (no keychain
in the test container), window transparency on screen (the test X server has no compositor that
shows it), Windows and macOS, your real desktop.

Two commits tonight left the tree briefly broken and were fixed by the next commit
(`b4ee535` build, `53f8edb` one unit test). Since then every commit passes a script that runs
fmt, clippy with default and minimal features, and all tests first.

## Project completion

About **80%** of the kickoff, weighting the nine milestones equally:

| Phase | Done | Still missing |
|---|---:|---|
| 0 Design, 1 Terminal core | 100% | |
| 2 Shell UI | 97% | UI themes beyond the scheme-derived one |
| 3 Modules | 100% | |
| 4 Connections | 92% | SSH jump hosts, X11 and agent forwarding, Pageant, a prompt panel for OTP |
| 5 Migration and sync | 88% | sync diff dialog and restore UI; Tabby vault and keychain passwords still through the CLI |
| 6 AI | 92% | a test against a real provider |
| 7 Parity and plugins | 60% | quake, background image, mcp-server, WASM plugin host, settings UIs for highlight, title control and quick commands |
| 8 Packaging and release | 5% | installers, signing, updater, site (CI and release skeletons exist) |

`docs/PARITY.md`: 36 done, 11 in progress, 11 to do.

## Decisions needed

1. **WASM plugin host.** wasmtime (your ADR choice) adds 15.09 MB: the default binary would be
   about 48 MB against 35 MB. Options: a separate plugin-enabled build, a higher budget, or wasmi
   (2.97 MB, no WIT or component model).
2. **Verify host keys.** Tabby lets users turn host key checks off. DuskTerm keeps them always on;
   say if you want the switch.
3. **A real AI provider test**: which provider and model to try first.
4. **Memory metric**: keep `Private_Clean + Private_Dirty` (moves with the page cache) or
   measure anonymous memory and code pages separately.
5. **Binary budget**: 176 KB are left under 35 MB, so the next features will need a raise or more
   size work.
6. **Next priority**: Phase 8 packaging (Windows build for the office PC), the rest of Phase 7
   (mcp-server, quake), or the SSH gaps (jump hosts).
