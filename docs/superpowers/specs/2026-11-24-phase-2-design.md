# DuskTerm Phase 2 Design: Shell UI

Status: autonomous work authorized by the owner on 2026-11-24, to be reviewed afterwards.

## Intent

Turn the single terminal into a daily-usable application with Tabby's layout and flows: tabs, nested
splits, session restore, local profiles, command palette, configurable multi-chord hotkeys, themes,
settings and versioned configuration. Efficiency stays first: closed tabs release everything, and idle
stays at 0% CPU.

## Requirements

- Tabs on any window side, reorderable, with color and rename. New, close, reopen, duplicate, cycle, `tab-N`.
- Unlimited nested splits with mouse and keyboard resize, focus navigation and pane maximize.
- Tab and layout restore between sessions, including each pane's profile and working directory.
- Profile selector and command palette with fuzzy search.
- Local profiles: command, arguments, environment, working directory, color, icon. Detect installed shells.
- Hotkeys configurable, including multi-chord, with Tabby's action ids and Linux defaults.
- UI themes and color schemes, including Tabby's community schemes with attribution. Font, ligatures, opacity.
- Settings sections: Appearance, Color scheme, Terminal, Hotkeys, Profiles & connections, Window, Vault,
  Modules/Plugins, Config file. Vault and Modules are placeholders until their phases.
- Versioned TOML config with migrations, hot reload and a raw editor.
- Syncable settings are separated from device-local state.
- A welcome hook for the mascot and for proposing Tabby import.

## Decisions

- Config files: `config.toml` (syncable), `local.toml` (device), `session.toml` (restore). Atomic writes.
  An invalid file never overwrites the user's text and the last valid config stays active.
- Pure models live in `dt-config`, `dt-core` and `dt-ui`. GPUI views are thin and live in `apps/duskterm`.
- Custom GPUI widgets instead of `gpui-component`, to keep the dependency diet.

## Non-goals

SSH and other connections, modules, vault contents, AI, sync, quake and packaging. Background shells are
not kept alive across restarts: restore starts fresh shells in the saved directories.

## Acceptance

UX equivalent to Tabby on the core items of `docs/PARITY.md`. Unit and real-input tests pass. Idle CPU stays
~0%, and a closed tab returns its memory.
