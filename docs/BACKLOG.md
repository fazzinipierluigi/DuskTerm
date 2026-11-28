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

## Updater: deliver the ConPTY bundle (2026-11-28)

The self-updater (`crates/modules/updater`) replaces only `duskterm.exe`. On Windows the release
zip also holds `conpty.dll`, `OpenConsole.exe` and `LICENSE-ConPTY.txt`; an install updated in
place keeps the bundle it was installed with, never receives a newer pinned version, and an
install from before the bundle stays on the system ConPTY. New installs from the zip are fine.
A fix needs:

- a manifest extension (owner-approved format, `docs/updater-manifest.md`): extra files per
  target, each with `url`, `sha256` and `size`, covered by the same signature;
- a staged swap of every file in the install directory: download and verify all files first,
  then rename each aside (`<name>.old`, as the executable already is) and move the new one in,
  rolling all of them back if one rename fails. A running `OpenConsole.exe` (one per open tab)
  cannot be overwritten but can be renamed, like the running `duskterm.exe`.

## Existing features still to wire into the UI

- SFTP panel like Tabby's: the SFTP core (list, upload, download, safe file names) is tested but has no panel yet.
- Telnet, serial, ZMODEM: tested cores, no UI.
