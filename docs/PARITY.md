# Tabby parity checklist

Status updated on 2026-11-26, night: pre-benchmark plan closed (optimization round in `docs/benchmarks/optimization-2026-11-26.md`).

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
| Tab and profile color | built-in | `tabby-core/src/api/profileProvider.ts:16` | 2 | done |
| Unlimited nested splits | built-in | `tabby-core/src/components/splitTab.component.ts:199` | 2 | done |
| Keyboard pane navigation | built-in | `tabby-core/src/components/splitTab.component.ts:309` | 2 | done |
| Tab and layout restore | built-in | `tabby-core/src/configDefaults.yaml:42` | 2 | done |
| Profile selector | built-in | `tabby-core/src/commands.ts:21` | 2 | done |
| Command palette | built-in | `tabby-core/src/components/appRoot.component.ts:13` | 2 | done |
| Custom shell profiles | built-in | `tabby-local/src/api.ts:66` | 2 | done (profile editor and profiles page) |
| Multi-chord hotkeys | built-in | `tabby-core/src/services/hotkeys.service.ts:266` | 2 | done |
| UI themes | built-in | `tabby-core/src/services/themes.service.ts:10` | 2 | done (Theme dropdown on the Window page: "Follow the color scheme", the owner's eight built-in themes with Dusk Raccoon as the default, and custom theme files; see `docs/ui-themes.md`) |
| Custom CSS (`appearance.css`) | built-in | `tabby-core/src/services/themes.service.ts:226` | 2 | won't-do (GPUI has no CSS; UI themes cover the colors; not shown in settings) |
| Community color schemes | built-in | `tabby-community-color-schemes/src/colorSchemes.ts:2` | 2 | done |
| Fonts and ligatures | built-in | `tabby-terminal/src/components/appearanceSettingsTab.component.pug:24` | 1 | done |
| Opacity and blur | built-in | `app/lib/window.ts:117` | 2 | done (blur depends on the compositor) |
| Raw config editor | built-in | `tabby-settings/src/components/settingsTab.component.pug:151` | 2 | done (Config file page: edit in the app, "Save and apply" shown only while the text is valid, else "Invalid syntax" with the first error line) |
| Portable mode | built-in | `app/lib/portable.ts:7` | 8 | todo |
| Native Nerd Fonts (JetBrains Mono) | new | none | 1 | done |
| Tabby's settings pages, in Tabby's order | built-in | `tabby-settings/src/components/settingsTab.component.pug` | 2 | done (rows DuskTerm cannot support yet are shown disabled) |
| Font picker with Nerd Fonts downloads | new | none | 2 | done |
| Interface languages (Italian from Tabby's catalog) | built-in | `locale/it-IT.po` | 2 | done (settings, profile editor, menus, palette, SFTP panel, notices; error detail from the system or server stays in its own language; command-line output stays English) |
| Clickable links | built-in | `tabby-linkifier/src/api.ts:3` | 7 | done |

## Modules

| Module or feature | Origin | Tabby evidence | Phase | Status |
|---|---|---|---|---|
| `quake` dropdown window | built-in | `tabby-core/src/configDefaults.yaml:4` | 7 | done on X11 (Window page Docking: side, always on top, size, space; global "Toggle terminal window" hotkey, Ctrl-Space, shows and hides the window; imported). The hotkey acts only while docked or when set in the config; otherwise Ctrl-Space goes to the terminal. Wayland: no global hotkey and no placement, the in-app hotkey only minimizes. Windows and macOS with their builds |
| `ssh` client | built-in | `tabby-ssh/src/services/ssh.service.ts` | 4 | done (in the default build: password, key, keychain or vault passwords, host keys, reconnect) |
| SSH jump hosts | built-in | `tabby-core/src/services/config.service.ts:376` | 4 | done |
| SSH port forwarding | built-in | `tabby-electron/src/sshImporters.ts:32` | 4 | done (Local, Remote, Dynamic; editor Ports page; imported) |
| SSH X11 forwarding | built-in | `tabby-electron/src/sshImporters.ts:24` | 4 | done |
| SSH agent authentication | built-in | `tabby-ssh` auth "agent" | 4 | done |
| SSH agent forwarding | built-in | `tabby-electron/src/sshImporters.ts:30` | 4 | done |
| Pageant | built-in | `tabby-ssh/src/components/sshSettingsTab.component.pug:39` | 4 | done (Tabby's agent type: Auto, Pageant or a named pipe, on Windows) |
| Keyboard-interactive auth | built-in | `tabby-ssh/src/components/keyboardInteractiveAuthPanel.component.ts:16` | 4 | done |
| Known hosts | built-in | `tabby-ssh/src/components/hostKeyPromptModal.component.pug:13` | 4 | done |
| Login scripts | built-in | `tabby-terminal/src/middleware/loginScriptProcessing.ts:5` | 4 | done (SSH, Telnet and serial) |
| `sftp` | built-in | `tabby-ssh/src/session/sftp.ts:45` | 4 | done (panel on the SSH connection, transfers, sudo, edit) |
| `zmodem` | built-in | `tabby-terminal/src/features/zmodem.ts:329` | 4 | done (send and receive, tested with lrzsz) |
| `telnet` | built-in | `tabby-telnet/src/session.ts:61` | 4 | done |
| `serial` connections | built-in | `tabby-serial/src/api.ts:44` | 4 | done |
| Serial readline and hex input | built-in | `tabby-serial/src/profiles.ts:27` | 4 | done |
| Serial hexdump output | built-in | `tabby-serial/src/profiles.ts:28` | 4 | done |
| Serial newline conversion | built-in | `tabby-serial/src/profiles.ts:29` | 4 | done |
| Serial auto-reconnect | built-in | `tabby-serial/src/components/serialTab.component.ts:42` | 4 | done (a lost port retries after 1 s, doubling to 10 s, with the default "Auto" unless the session ended cleanly and always with "Reconnect"; never with "Keep", "Close" or after a disconnect by hand. Tabby retries only with "Reconnect". The pending readline text survives and is sent once) |
| Connection toolbar, tab menu Disconnect/Reconnect, restart hotkeys | built-in | `tabby-ssh/src/components/sshTab.component.pug:1`, `tabby-terminal/src/tabContextMenu.ts:94`, `tabby-ssh/src/config.ts:16` | 4 | done (status dot, target, Reconnect; SFTP and Ports while an SSH session is open; serial Disconnect/Reconnect or Connect; hover reveal and Pin; `restart-ssh-session`, `restart-telnet-session`, `restart-serial-session` unbound and imported. Ports lists the forwards read only; no baud rate change yet) |
| Serial timestamps | new | Not found in Tabby at this commit | 4 | done |
| `vault` | built-in | `tabby-core/src/services/vault.service.ts:106` | 4 | done (settings page, SSH passwords, secrets, import) |
| `linkifier` | built-in | `tabby-linkifier/src/api.ts:3` | 7 | done (no hover underline yet) |
| `auto-sudo` | built-in | `tabby-auto-sudo-password/src/decorator.ts:6` | 7 | done |
| `quick-cmds` | plugin | README, `tabby-quick-cmds` | 7 | done (settings page: add, delete) |
| `save-output` | plugin | README, `tabby-save-output` | 7 | done (one-shot save and continuous logging) |
| `highlight` | plugin | README, `tabby-highlight` | 7 | done (settings page: add, delete) |
| `title-control` | plugin | README, `terminus-title-control` | 7 | done (settings page: prefix, suffix, length) |
| `workspaces` | plugin | README, `tabby-workspace-manager` | 7 | done |
| `background` | plugin | README, `tabby-background` | 7 | done (settings page: image, opacity) |
| `docker` | plugin | README, `tabby-docker` | 7 | done ("Containers: Open" and profile selector entries; Docker, Podman, Incus, LXD, libvirt, Proxmox CT/VM, here and on the focused SSH tab's host) |
| `search-web` | plugin | README, `tabby-search-in-browser` | 7 | done |
| `mcp-server` | plugin | README, `tabby-mcp-server` | 7 | done (stdio bridge, see docs/mcp-server.md) |
| `ai` | new | Inspired by iTerm2 AI Chat, no code reuse | 6 | done (Anthropic, OpenAI-compatible and Gemini providers, chat, approval, audit; not yet tested against a real provider) |
| `sync-gist` | new | Related plugin: `terminus-sync-config` | 5 | done (Gist transport, settings page, automatic and periodic sync with backoff, conflict dialog with a line diff, snapshot restore page) |
| `tabby-import` | new | Vault format in `docs/RISKS.md` | 5 | done (in-app preview and import; CLI for Tabby vault and keychain passwords) |
| `updater` | new | none | 8 | done (feed disabled until the public repository) |
| `stats` system stats bar | new | `docs/BACKLOG.md` | 8 | done (local and SSH sources, any side, customizable items; idle cost in `docs/benchmarks/optimization-2026-11-26.md`) |
| `tmux` sessions and control mode | new | `docs/BACKLOG.md` | 8 | done (local and over SSH; control mode with windows as tabs and panes as splits) |
| `harness` AI coding harnesses | new | `docs/BACKLOG.md` | 8 | done (detect, install, launch, MCP connect, events, stats items, launch acceleration; see `docs/harnesses.md`) |
| WASM plugin host | new | Tabby uses JavaScript plugins | 7 | done (see plugins/README.md) |
