# Changelog

All notable changes are documented here. Entries are generated from Conventional Commits.

## Unreleased

## 0.1.0

First public preview, released on the stable channel. DuskTerm is usable day to day: expect
rough edges and report them.

### Terminal

- Own grid and scrollback on `vte`, GPU rendering through GPUI, reflow on resize, search,
  linkifier, highlights, save output and web search on the selection.
- Tabs, splits with pane header bar, workspaces, tab colors, quake mode, opacity and
  background images.
- Tabby's thin window frame, settings as a tab, Tabby's hotkeys, color schemes and Italian
  translations, custom schemes and UI themes, font picker with Nerd Fonts download.

### Connections

- SSH in the default build: password, key, agent, keyboard-interactive, jump hosts, agent and
  X11 forwarding, local, remote and dynamic port forwarding, session restore that reconnects
  like Tabby, OpenSSH `known_hosts` format (reads `~/.ssh/known_hosts`).
- Profiles with Tabby's edit dialog; in-app Tabby import with passwords, login scripts and
  environment variables.
- Encrypted vault for secrets, else the system keychain; config sync.

### Optional modules (off by default)

- AI chat with OpenAI-compatible, Ollama and Anthropic providers and command approval.
- AI harness integration (Claude Code, Codex, OpenCode, Gemini CLI, pi, DeepSeek Harness),
  MCP server, system stats bar, tmux control mode, containers (Docker, Podman, Incus/LXC,
  libvirt, Proxmox), WASM plugins with a git installer.

### Platforms and updates

- Linux x86-64 and aarch64 with an install script (system-wide or per user, menu entry and
  icon), macOS universal as `DuskTerm.app`, Windows x64 and arm64 with Microsoft's ConPTY and
  OpenConsole bundled and the icon in the exe.
- Signed self-updater for Linux x86-64 and Windows, which also updates the ConPTY bundle, with
  two channels: Stable (default) and Canary (also release candidates, alpha and beta builds).

### Known limits

- macOS and Linux aarch64 builds have not been tried by hand yet.
- Telnet, serial, ZMODEM and the SFTP panel have tested cores but no UI yet.
- No public module API yet.
