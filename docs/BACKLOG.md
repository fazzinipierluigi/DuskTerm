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

Use tmux sessions from DuskTerm, locally or over SSH. Depth to agree: attach and list sessions, or map tmux windows and panes to DuskTerm tabs and splits (control mode, as iTerm2 does; GPL code must not be copied, only the public tmux protocol used).

### Less common connection protocols

Telnet and serial cores exist and need UI wiring (already in the agreed plan). Further candidates to evaluate: Mosh, RDP or VNC launchers, and others the owner names.

### Virtualization and containers

Native integration with container and virtualization systems: list and open shells in containers (Docker, Podman), and possibly LXC, libvirt or Proxmox machines. A `docker` module crate exists as an empty scaffold.

## Existing features still to wire into the UI

- SFTP panel like Tabby's: the SFTP core (list, upload, download, safe file names) is tested but has no panel yet.
- Telnet, serial, ZMODEM: tested cores, no UI.
