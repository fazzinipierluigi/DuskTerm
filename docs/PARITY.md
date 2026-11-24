# Tabby parity checklist

Reference: Tabby commit `467ce8ebfa467fb88cf6d154c9a5891e3d3647f0` (2026-10-06, MIT).
Paths are relative to `reference/tabby`.

Status values: `todo`, `in-progress`, `done`, `won't-do (reason)`. Phase 0 spikes are throwaway and do not count.

Origin values: **built-in** ships with Tabby. **plugin** is a community plugin listed in Tabby's README.
**new** is a DuskTerm requirement with no Tabby equivalent.

## Core

| Feature | Origin | Tabby evidence | Phase | Status |
|---|---|---|---|---|
| Tabs on any window side | built-in | `tabby-core/src/components/appRoot.component.pug:18` | 2 | done |
| Tab reorder | built-in | `tabby-core/src/components/appRoot.component.ts:5` | 2 | done |
| Tab rename | built-in | `tabby-core/src/components/appRoot.component.pug:48` | 2 | done |
| Tab and profile color | built-in | `tabby-core/src/api/profileProvider.ts:16` | 2 | in-progress (stored and drawn, no picker yet) |
| Unlimited nested splits | built-in | `tabby-core/src/components/splitTab.component.ts:199` | 2 | done |
| Keyboard pane navigation | built-in | `tabby-core/src/components/splitTab.component.ts:309` | 2 | done |
| Tab and layout restore | built-in | `tabby-core/src/configDefaults.yaml:42` | 2 | done |
| Profile selector | built-in | `tabby-core/src/commands.ts:21` | 2 | done |
| Command palette | built-in | `tabby-core/src/components/appRoot.component.ts:13` | 2 | done |
| Custom shell profiles | built-in | `tabby-local/src/api.ts:66` | 2 | in-progress (edited in the config file, no form yet) |
| Multi-chord hotkeys | built-in | `tabby-core/src/services/hotkeys.service.ts:266` | 2 | in-progress (matcher and config done, the settings recorder takes one chord) |
| UI themes | built-in | `tabby-core/src/services/themes.service.ts:10` | 2 | in-progress (UI follows the color scheme, no separate themes) |
| Community color schemes | built-in | `tabby-community-color-schemes/src/colorSchemes.ts:2` | 2 | done |
| Fonts and ligatures | built-in | `tabby-terminal/src/components/appearanceSettingsTab.component.pug:24` | 1 | done |
| Opacity and blur | built-in | `app/lib/window.ts:117` | 2 | todo |
| Raw config editor | built-in | `tabby-settings/src/components/settingsTab.component.pug:151` | 2 | in-progress (opens the file in the system editor) |
| Portable mode | built-in | `app/lib/portable.ts:7` | 8 | todo |
| Native Nerd Fonts (JetBrains Mono) | new | none | 1 | done |

## Modules

| Module or feature | Origin | Tabby evidence | Phase | Status |
|---|---|---|---|---|
| `quake` dropdown window | built-in | `tabby-core/src/configDefaults.yaml:4` | 7 | todo |
| `ssh` client | built-in | `tabby-ssh/src/services/ssh.service.ts` | 4 | in-progress (shell, password and key auth, host keys; feature off by default) |
| SSH jump hosts | built-in | `tabby-core/src/services/config.service.ts:376` | 4 | todo |
| SSH port forwarding | built-in | `tabby-electron/src/sshImporters.ts:32` | 4 | todo |
| SSH X11 forwarding | built-in | `tabby-electron/src/sshImporters.ts:24` | 4 | todo |
| SSH agent forwarding | built-in | `tabby-electron/src/sshImporters.ts:30` | 4 | todo |
| Pageant | built-in | `tabby-ssh/src/components/sshSettingsTab.component.pug:39` | 4 | todo |
| Keyboard-interactive auth | built-in | `tabby-ssh/src/components/keyboardInteractiveAuthPanel.component.ts:16` | 4 | todo |
| Known hosts | built-in | `tabby-ssh/src/components/hostKeyPromptModal.component.pug:13` | 4 | done |
| Login scripts | built-in | `tabby-terminal/src/middleware/loginScriptProcessing.ts:5` | 4 | todo |
| `sftp` | built-in | `tabby-ssh/src/session/sftp.ts:45` | 4 | in-progress (client only, no browser tab) |
| `zmodem` | built-in | `tabby-terminal/src/features/zmodem.ts:329` | 4 | in-progress (framing only, no transfer) |
| `telnet` | built-in | `tabby-telnet/src/session.ts:61` | 4 | in-progress (protocol and session, not selectable yet) |
| `serial` connections | built-in | `tabby-serial/src/api.ts:44` | 4 | in-progress (session, not selectable yet) |
| Serial readline and hex input | built-in | `tabby-serial/src/profiles.ts:27` | 4 | todo |
| Serial hexdump output | built-in | `tabby-serial/src/profiles.ts:28` | 4 | in-progress (core only) |
| Serial newline conversion | built-in | `tabby-serial/src/profiles.ts:29` | 4 | in-progress (core only) |
| Serial auto-reconnect | built-in | `tabby-serial/src/components/serialTab.component.ts:42` | 4 | todo |
| Serial timestamps | new | Not found in Tabby at this commit | 4 | in-progress (core only) |
| `vault` | built-in | `tabby-core/src/services/vault.service.ts:106` | 4 | in-progress (encrypted store, not wired to the UI) |
| `linkifier` | built-in | `tabby-linkifier/src/api.ts:3` | 7 | todo |
| `auto-sudo` | built-in | `tabby-auto-sudo-password/src/decorator.ts:6` | 7 | todo |
| `quick-cmds` | plugin | README, `tabby-quick-cmds` | 7 | in-progress (config-driven picker, no editor UI) |
| `save-output` | plugin | README, `tabby-save-output` | 7 | todo |
| `highlight` | plugin | README, `tabby-highlight` | 7 | todo |
| `title-control` | plugin | README, `terminus-title-control` | 7 | todo |
| `workspaces` | plugin | README, `tabby-workspace-manager` | 7 | todo |
| `background` | plugin | README, `tabby-background` | 7 | todo |
| `docker` | plugin | README, `tabby-docker` | 7 | todo |
| `search-web` | plugin | README, `tabby-search-in-browser` | 7 | todo |
| `mcp-server` | plugin | README, `tabby-mcp-server` | 7 | todo |
| `ai` | new | Inspired by iTerm2 AI Chat, no code reuse | 6 | in-progress (safety core and agent loop, no provider or chat UI) |
| `sync-gist` | new | Related plugin: `terminus-sync-config` | 5 | in-progress (encrypted core with merge, no GitHub transport or UI) |
| `tabby-import` | new | Vault format in `docs/RISKS.md` | 5 | in-progress (CLI preview and apply with vault, no wizard) |
| `updater` | new | none | 8 | todo |
| WASM plugin host | new | Tabby uses JavaScript plugins | 7 | todo |
