# Autonomous work report, 2026-11-24

Every choice, with reason, alternative and cost to reverse, is in `docs/AUTONOMOUS-DECISIONS.md`. Open defects are in `docs/RISKS.md`.

## State by phase

| Phase | State | Usable in the app today |
|---|---|---|
| 2 Shell UI | Done, with listed gaps | Tabs, splits, palette, hotkeys, settings, themes, session restore |
| 3 Modules | Done | Modules page, hot toggle, quick commands |
| 4 Connections | Partial | SSH only with `--features ssh`. Vault, Telnet, serial, SFTP and ZMODEM are tested cores, not wired |
| 5 Migration and sync | Partial | `--import-tabby` works on fixtures. Sync has no GitHub transport or UI |
| 6 AI | Partial | Nothing yet. Safety core and agent loop only, no provider or chat panel |
| 7 Parity and plugins | Not started | |
| 8 Packaging and release | Not started | |

## Verification

359 automated tests, 38 real-input UI flows and 8 SSH flows pass. `clippy`, `cargo deny` and the Phase 1 smoke tests pass. Default binary: 28.68 MB. Last full benchmark (Phase 4): idle private memory 23.63 MiB, idle CPU 0%, `cat` 500 MB at 1.06× Alacritty.

Not verified: Windows, macOS, Wayland keyboard input, real IME, real OpenSSH, serial or Telnet systems, the owner's real Tabby config, GitHub, any real AI provider.

## Decisions needed

1. Binary budget: raise it to 35 MB to enable SSH by default (31.73 MB), or keep SSH optional.
2. HTTP/TLS dependency for Gist sync, AI providers and the updater.
3. WASM runtime for third-party plugins (over 1 MB, with its own runtime).
4. Vault and sync on-disk formats, before any release.
5. Next priority: wire existing cores into the UI, or continue with Phases 7 and 8.
