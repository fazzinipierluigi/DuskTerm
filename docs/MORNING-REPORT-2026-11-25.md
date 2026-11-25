# Autonomous work report, 2026-11-25

Second night of autonomous work, on `develop`, no push. Every choice, with reason, alternative and
cost to reverse, is in `docs/AUTONOMOUS-DECISIONS.md` under "Owner decisions (2026-11-25)",
"Second night (2026-11-25)" and "Phase 7 work (2026-11-25)". Measurements are in
`docs/benchmarks/optimization-2026-11-25.md`. Feature status is in `docs/PARITY.md`.

## Done tonight

| Area | What works now |
|---|---|
| Tabby settings | Every page in Tabby's order: Application (Language), Appearance (font picker, fallback font), Profiles, Terminal (bold as bright, bracketed paste, paste transforms, bell, auto-open, link key), Color scheme (mode, 256-color palette, dark and light lists), Config sync, Hotkeys (Tabby's chip table), Plugins (Available and Installed), SSH (warn on close), Vault (Tabby's layout), Window, Config file (file view, syntax check, defaults). Rows DuskTerm cannot support yet are shown disabled with the reason |
| Fonts | One picker: the embedded font, every Nerd Fonts family (downloaded and checked when chosen, real download tested) and installed monospaced fonts |
| Italian | The interface follows Tabby's own Italian catalog, so the words match the Tabby you use. Language: Automatic, English, Italiano |
| Your Tabby config | Imported now: `language`, `enableWelcomeTab`, `recoverTabs`, `terminal.font`, `profileDefaults`, the line editing keys (Ctrl-Left/Right, Ctrl-Backspace...), `clickableLinks.modifier`, the Terminal page keys. Read locally only, never committed |
| AI assistant | Module, off by default. Anthropic, OpenAI-compatible (Ollama, LM Studio, OpenRouter) and Gemini; chat panel; every command waits for an approval card; audit log. Flow passes against a scripted server: explain error, propose fix, approve, run, verify |
| Config sync | GitHub Gist transport (private Gist, end-to-end encrypted) and the Config sync page: token, passphrase, Sync now, automatic sync |
| Phase 7 modules | Clickable links (linkifier, on), search the selection on the web, save a pane's output, Docker containers, title control |
| Optimization | Fat LTO: 3.7 MB smaller binary for the same code. Idle memory 26.12 MiB (was 27.68). `cat` 500 MB 0.91× Alacritty. Binary 32.81 MiB with everything above |

## Verification

All automated tests pass; `clippy` clean with default and minimal features; `cargo deny` passes.
Real-key flows on the release binary: 188 checks in 8 flows, plus the new links (3), extras (2)
and docker (2) flows on the latest build.

Not verified: a real AI provider (your choice for tonight), the sync page end to end (no keychain
in the test container), Windows and macOS, your real desktop.

## Project completion

About **75%** of the kickoff, weighting the nine milestones equally:

| Phase | Done |
|---|---:|
| 0 Design, 1 Terminal core | 100% |
| 2 Shell UI | 95% (UI themes, opacity, tab color picker) |
| 3 Modules | 100% |
| 4 Connections | 85% (SSH jump hosts, port, X11 and agent forwarding, keyboard-interactive) |
| 5 Migration and sync | 80% (import wizard UI, sync diff dialog and interval) |
| 6 AI | 85% (real provider test, marker fallback without shell integration) |
| 7 Parity and plugins | 45% (highlight, workspaces, background, quake, mcp-server, WASM host) |
| 8 Packaging and release | 5% (installers, signing, CI, updater, site) |

`docs/PARITY.md`: 31 done, 11 in progress, 17 to do.

## Decisions needed

1. **WASM plugin host.** wasmtime (your ADR choice) adds 15.09 MB: the default binary would be
   about 48 MB against 35 MB. Options: a separate plugin-enabled build, a higher budget, or wasmi
   (2.97 MB, no WIT or component model).
2. **Verify host keys.** Tabby lets users turn host key checks off. DuskTerm keeps them always on
   for now; say if you want the switch.
3. **AI test with a real provider**: which provider and model to try first.
4. **Next priority**: finish Phase 7 (highlight, workspaces, mcp-server), the SSH gaps of Phase 4,
   or start Phase 8 packaging.
