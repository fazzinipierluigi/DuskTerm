# Backlog

Owner requests to plan after the current implementation work. Each becomes an optional module, off by default unless the owner decides otherwise, and must cost nothing while disabled.

## Plugins requested on 2026-11-24

### Done (pre-benchmark plan, 2026-11-26)

The four plugins below are implemented as optional modules, off by default, in
`docs/superpowers/plans/2026-11-26-pre-benchmark-realism.md`:

- AI harness integration (`harness`, Tasks 21 and 21b): Claude Code, Codex, OpenCode, Gemini CLI,
  pi and DeepSeek Harness; detection, official install and update commands, launch profiles,
  MCP connection, hook events (notices, tokens, cost), OSC 9/777 notices and launch
  acceleration. See `docs/harnesses.md`.
- System stats bar (`stats`, Tasks 17, 18 and 18b): local and SSH sources, a customizable bar on
  any side, plus the harness and process items of Task 21b.
- tmux integration (`tmux`, Tasks 19 and 19b): list, attach and create sessions locally or over
  SSH, and control mode with windows as tabs and panes as splits; control tabs come back after a
  restart by attaching to the same session again. Only the public tmux protocol is used.
- Virtualization and containers (`docker`, shown as "Containers", Task 20): Docker, Podman,
  Incus/LXC, libvirt and Proxmox shells.

### Less common connection protocols

Telnet and serial cores exist and need UI wiring (already in the agreed plan). Further candidates to evaluate: Mosh, RDP or VNC launchers, and others the owner names.

## Public module API (owner, 2026-11-26)

Next phase, after the Windows benchmark. Owner's words: "In una seconda fase aggiungiamo anche
delle api per i moduli in modo che chiunque possa scrivere i propri moduli e personalizzare
DuskTerm, il tutto andrà anche documentato con esempi".

- A WIT-based API surface for third-party WASM modules, versioned through the manifest's `api`
  field introduced by the pre-benchmark plan, so installed plugins keep working.
- A guide, a template repository, and example modules (a status-bar widget, a command, an output
  hook), each installable with the git installer.
- Storage (owner, 2026-11-26: an update must never delete what a module wrote): the storage API
  points only to `<data dir>/plugin-data/<id>/`, which updates never touch and uninstall removes
  only after its second confirmation. The install directory `<data dir>/plugins/<id>/` stays
  read-only to plugins: it holds only `plugin.toml`, the component and `install.toml`, and is
  replaced on every update (`docs/plugin-manifest.md`, "Plugin data").

## Existing features still to wire into the UI

- SFTP panel like Tabby's: the SFTP core (list, upload, download, safe file names) is tested but has no panel yet.
- Telnet, serial, ZMODEM: tested cores, no UI.

## Before 1.0.0 (owner, 2026-11-29)

- macOS: a shell started from the Dock or Finder is not a login shell, so it misses the `PATH`
  set in `~/.zprofile` and `/etc/zprofile` (Homebrew, `path_helper`). Terminal.app, iTerm2 and
  Alacritty start login shells on macOS. The fix must keep shell integration working: a login
  bash ignores `--rcfile`.
