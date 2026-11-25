# Autonomous work report, 2026-11-25

Second night of autonomous work, on `develop`, no push. 44 commits, 144 files changed. Every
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
| Optimization | Fat LTO: 3.7 MB smaller binary for the same code. Idle memory 26.12 MiB (was 27.68). `cat` 500 MB 0.91× Alacritty |

## Verification

FINAL_VERIFICATION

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
4. **Next priority**: Phase 8 packaging (Windows build for the office PC), the rest of Phase 7
   (mcp-server, quake), or the SSH gaps (jump hosts).
