# Backlog

Owner requests to plan after the current implementation work. Each becomes an optional module, off by default unless the owner decides otherwise, and must cost nothing while disabled.

## Plugins requested on 2026-11-24

### AI harness integration

Integration with the main AI coding harnesses. Scope, harness list and depth (launch profiles, session awareness, shared context with the DuskTerm AI module) to be agreed with the owner before planning.

### System stats bar

A bar the user can place on any of the four window sides. It shows statistics of the machine the focused tab runs on: the local computer, or the server of an SSH tab.

- Metrics: CPU load, RAM, disk, network.
- Local data from the operating system. Remote data over the existing SSH connection, without installing anything on the server.
- Open points: refresh rate and its CPU cost (idle CPU budget ~0%), how remote stats are gathered on non-Linux servers, and per-tab or per-pane source.

### tmux integration

Use tmux sessions from DuskTerm, locally or over SSH: list, attach and create sessions, and control mode with tmux windows as tabs and panes as splits (owner, 2026-11-26; planned in `docs/superpowers/plans/2026-11-26-pre-benchmark-realism.md`, Tasks 19 and 19b). Only the public tmux protocol is used; GPL code must not be copied.

### Less common connection protocols

Telnet and serial cores exist and need UI wiring (already in the agreed plan). Further candidates to evaluate: Mosh, RDP or VNC launchers, and others the owner names.

### Virtualization and containers

Native integration with container and virtualization systems: list and open shells in containers (Docker, Podman), and possibly LXC, libvirt or Proxmox machines. A `docker` module crate exists as an empty scaffold.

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
