# Pre-benchmark realism: design

Date: 2026-11-26. Status: approved by the owner ("procedi come hai descritto"); controller calls marked as such.

## Intent and why

The owner will benchmark DuskTerm on weak Windows office PCs with the kit in `bench/windows`. The
numbers (idle memory, per-tab memory, cold start, CPU) only mean something if the package holds
what the real product will hold. Owner's words: "il self updater, il pageant, Serial, finalizza le
funzioni lasciate come parziali, aggiungi i plugin che ti ho richiesto tranne quello degli altri
protocolli". Later addition: "un installer/unistaller per i moduli di terze parti, si inserisce il
repository del modulo di un server git e l'installer fa il suo".

So, before the benchmark: Pageant and the remaining serial features, every `in-progress` row of
`docs/PARITY.md`, the self-updater, a git installer for third-party plugins, and the four backlog
plugins. Then the Windows kits are rebuilt.

## Goals

- A. Pageant and serial. B. Every `in-progress` PARITY row becomes `done`. C. Updater and plugin
  installer. D. System stats bar, tmux, containers and virtualization, AI harness integration.
- Every new module is optional, off by default, and costs no threads, allocations or UI while
  disabled.
- The rebuilt kits (gnu and msvc-xwin) contain all of the above and state the updater state they
  ran with.

## Non-goals

- The "less common connection protocols" plugin (Mosh, RDP, VNC): explicitly excluded by the owner.
- API clients for Docker, Podman, Incus, libvirt or Proxmox: the CLIs only.
- A public update feed: it waits for the public repository (the release key pair is generated
  now, its public key embedded only at release).
- A real AI provider test: the owner does it himself.
- Tuning the colors of the built-in "Dusk" UI themes: the owner reviews them later.
- Public module API plus docs with examples: next phase, after the benchmark (owner, 2026-11-26;
  entry in `docs/BACKLOG.md`). This plan keeps the plugin manifest and install layout stable and
  versioned so that phase builds on them without breaking installed plugins.
- Tabby's custom CSS (`appearance.css`): GPUI has no CSS; recorded as won't-do.

## Anti-goals

- No telemetry. The updater sends a plain GET for the manifest and the file, nothing else.
- No update that replaces the binary before the signature, size and SHA-256 all pass. No downgrade.
- No build toolchain and no script from a plugin repository ever runs.
- No harness config file is edited without the user confirming.
- No sampling, timers or SSH channels for the stats bar while it is hidden or off.

## Constraints

From `CLAUDE.md`, verbatim where they are rules:

- Budgets: idle **anonymous memory** (`Anonymous` in `smaps_rollup`) target ≤ 35 MB, with code
  pages (`Private_Clean`) reported beside it, per-tab ≤ 6 MB, disabled module ~0, cold start
  ≤ 150 ms, latency ≤ 8 ms, idle CPU ~0%, 500 MB `cat` within 1.5× Alacritty, binary ≤ 60 MB.
- Retained code: `clippy::pedantic`, no `unwrap`/`expect` outside tests, `thiserror` in
  libraries, `anyhow` in apps, `tracing`, no telemetry.
- Disabled modules must cost no threads, allocations or UI.
- License: MIT. Never copy or translate kitty or iTerm2 code (GPL). Tabby (MIT) is a behavior
  and wording reference (`reference/tabby`, commit `467ce8eb`).
- Code, identifiers, commits and technical docs in English; owner reports in Italian.
- Work on `develop`; no remote, no push.
- Ask before: irreversible on-disk formats, product dependencies over 1 MB or with their own
  runtime, budget changes. The plan marks such points "needs owner OK".
- Windows-only code compiles in the gnu cross build (`bench/windows/cross`). Linux is unaffected.

## Decisions

### Order

Blocks A, B, C, D in that order, then a phase optimization round, then the kit rebuild (rebuild
only; the controller runs the xwin build, not the implementer).

### A. Pageant and serial

- Pageant: SSH agent auth on Windows through PuTTY's Pageant, as Tabby's `ssh.agentType`
  (`auto`, `pageant`, `pipe`) and `ssh.agentPath`. Auto, as Tabby: the OpenSSH pipe
  `\\.\pipe\openssh-ssh-agent` if it exists, else Pageant if running, else a notice. When
  `SSH_AUTH_SOCK` is set it wins on every platform. `cfg(windows)` only for the I/O; the choice
  logic is a pure function tested on Linux. russh 0.65 already provides
  `AgentClient::connect_pageant` (crate `pageant` is in `Cargo.lock` for Windows): no new
  dependency.
- Serial: Tabby's input modes (`null` normal, `local-echo`, `readline`, `readline-hex`), output
  modes (text, hex) and input and output newline conversion, from the profile and imported. A
  real automatic reconnect: while the port is gone, retry with backoff (1 s doubling to 10 s)
  until it returns or the tab closes.
- Reconnect as Tabby (owner, 2026-11-26: "tasto riconnetti (come tabby) nelle connessioni ssh
  telnet e altre"). Tabby shows a terminal toolbar on connection tabs (revealed on hover at the
  top of the pane, pinnable): a green or red status dot, the target (`user@host:port`,
  `host:port`, `port (baud)`) and a "Reconnect" button; serial also has "Disconnect" and, when
  closed, "Connect". The tab context menu has "Disconnect" and "Reconnect" for every connection
  tab, and hotkeys `restart-ssh-session`, `restart-telnet-session`, `restart-serial-session`
  (unbound by default). "Press any key to reconnect" after a session ends already exists. All of
  these reuse the existing reconnect paths (SSH restore and reconnect, serial from the reconnect
  task); none adds a new connection path.

### B. Partial features

- UI themes: Tabby at the reference commit ships one theme, "Follow the color scheme". DuskTerm
  adds Tabby's Theme dropdown with that theme (default) plus fixed themes whose chrome does not
  follow the terminal scheme ("Dusk", "Dusk Light"). These two are provisional: the owner does
  not like the current colors and will review them later with us, so no effort goes into tuning
  their colors now.
- Custom UI themes (owner, 2026-11-26): users define their own UI themes as files, one TOML file
  per theme in `<config dir>/themes/`, listed in the Theme dropdown after the built-in ones and
  reloaded live through the existing file watcher. A broken file is skipped with a notice naming
  it; the others still load. The file keys are documented in `docs/ui-themes.md` and carry
  `version = 1`.
- Raw config editor: in-app editing as Tabby's Config file page: a text area, "Save and apply"
  only while the text parses and validates, "Invalid syntax" otherwise, "Show defaults", and the
  existing "Show config file".
- Italian: every remaining user-visible notice goes through the catalog (Tabby's string when one
  exists, else `duskterm-it-IT.po`), pinned by a test.
- save-output: continuous logging of a pane to a file, started and stopped from the palette and
  the tab menu, optionally automatic for new tabs, in addition to the one-shot save.
- sync-gist: a diff dialog on conflict (local and remote side by side, per line) and a restore
  page listing the local snapshots.
- Tabby vault and keychain passwords import through the Import page (today CLI only).
- Window controls (owner, 2026-11-26): with client-drawn decorations the window buttons sit
  flush in the right corner on Windows and Linux (the tab-bar end inset applies only to tabs and
  the settings gear), and in the left corner on macOS with macOS style and order (close,
  minimize, zoom traffic lights). macOS is compiled only; no macOS run is available.
- AI real provider test: removed from this work (owner, 2026-11-26: he does it himself when he
  has time). The PARITY note "not yet tested against a real provider" stays.

### C. Updater and plugin installer

Updater (module `updater`, PARITY row, Phase 8). Approaches:

1. **Signed feed from a configurable URL (chosen).** A JSON manifest with `version` and per-target
   entries `{url, sha256, size}`, plus a detached ed25519 signature of the manifest bytes. Works
   with any static host once the repository exists, and testable now with a local HTTP feed.
2. Check-only until the repository exists (notify, no install). Cheaper, but the benchmark would
   not contain the install path and the code would be written twice.

Rules of the chosen approach:

- Format approved (owner, 2026-11-26): the JSON manifest and the detached `.sig` of 64 raw bytes,
  on condition that every key is documented in `docs/updater-manifest.md`: each required and
  optional key, its type and what it must contain, an example manifest, and how the signature is
  computed and verified.
- Keys (owner, 2026-11-26): both key pairs are generated at implementation time, a development
  key and the release key. Both private keys live only in git-ignored `.private/`; they are never
  committed and never printed in logs or reports. Builds embed the development public key;
  switching to the release public key before the first release is a one-line change, documented
  in `docs/updater-manifest.md` and enforced by the release check. **The owner must back up the
  release private key offline**: if it is lost, shipped binaries can never verify another update.
- ed25519 through `ed25519-dalek` 3.0.0 and SHA-256 through `sha2`, both already in `Cargo.lock`
  (russh and wasmtime); HTTP through the approved `dt-http` (ureq) stack.
- Order: signature, then download, then size and SHA-256, then replace. Windows: rename the
  running exe aside, write the new one, offer restart, delete the old one on next start. Linux:
  replace in place only when the binary is user-writable and not package-managed; otherwise
  notify only. Never downgrade.
- Check on start at most once per day, plus a manual "Check for updates"; checks can be turned
  off. Until the public repository exists the default URL is empty, which disables checks; tests
  use a local feed. The bench kit records the updater state it ran with.

Plugin installer (controller calls):

- Third-party modules are the existing WASM plugins (`crates/dt-wasm-host`, `plugin.toml` plus
  `plugin.wasm` in `<data dir>/plugins/<name>/`).
- Fetch (controller call, owner 2026-11-26: users may not have git). Approaches:
  1. **A minimal built-in git smart-HTTP protocol v2 client (chosen)**, over the `dt-http`
     (ureq) stack: `ls-refs` resolves the latest tag, a branch or a given ref; `fetch` with
     `deepen 1` gets one commit; the packfile is parsed (zlib inflate, `OFS_DELTA` and
     `REF_DELTA` resolved), every object's SHA-1 id is verified, and only commit, tree and the
     two needed blobs (`plugin.toml`, `plugin.wasm`) are walked. Nothing else reaches the disk.
     Inflate through `flate2` and ids through `sha1`, both already in `Cargo.lock` (gpui and
     russh); no new dependency.
  2. System `git` CLI shallow clone (`git clone --depth 1`). Rejected: many users, Windows
     office PCs above all, have no git installed, and a clone writes the whole tree to disk.
  3. A git library (gix or git2). Rejected: over 1 MB, git2 brings libgit2.
- SSH git URLs (`git@host:path`, `ssh://`): the system `git` is used only if installed, else a
  clear message asks for the HTTPS URL. The resolved commit is recorded in every case.
- The repository holds `plugin.toml` and a prebuilt `.wasm` component; nothing is built or run
  from it. Manifest and component are validated (loaded in the WASM host) before install.
- Where each fact lives (controller ruling on the owner's question, 2026-11-26: "wasn't it better
  to declare everything in the manifest?" — yes):
  - Everything the author declares is in the plugin's manifest in the repository: `id`, `name`,
    `version`, `api` (integer, `1` today), `entry` (path of the `.wasm`, default `plugin.wasm`),
    requested `permissions`, `description`, `homepage`, `min_duskterm`. Existing manifests
    without `id`, `api` or `entry` read as `id = name`, `api = 1`, `entry = "plugin.wasm"`.
  - Only what the installer learns at install time (source URL, ref, resolved commit, install
    time) is written by DuskTerm, into one installed-state file per plugin (`install.toml`).
  - The permissions the user granted stay in the user's config: they are the user's choice, not
    the author's.
  - The manifest keys are documented in `docs/plugin-manifest.md`, as the updater keys are. The
    `api` field lets the next phase's public API evolve without breaking installed plugins.
- Install shows name, version, source URL, commit and requested permissions; the user confirms;
  only confirmed permissions are granted. Install goes to a temporary directory next to the
  plugins directory, then one rename.
- Update re-fetches, shows permission changes, confirms. Uninstall removes the directory and its
  config and permission entries; plugin data only after a second confirmation.
- UI on the Plugins settings page (install-from-URL field, list with Update and Uninstall) and in
  the palette.

### D. Backlog plugins

Each is an optional module, off by default.

- System stats bar: on any of the four window sides; CPU, RAM, disk and network of the focused
  pane's machine. Local Linux reads `/proc` and `statvfs`; Windows uses Win32 calls; remote Linux
  servers through one exec channel on the existing SSH connection that prints `/proc` samples in
  a loop, closed when the bar hides or the focus moves; non-Linux servers show "not available".
  Refresh 2 s by default, configurable; sampling only while the bar is visible.
- tmux: list, attach and create sessions locally and over SSH, offered as profile selector and
  palette entries (`tmux ls -F`, `attach -t`, `new -s`), and control mode (owner, 2026-11-26):
  `tmux -CC` over a local PTY or the SSH exec channel, tmux windows mapped to DuskTerm tabs and
  panes to splits, layout, resize, titles and focus kept in sync both ways, detach on close,
  re-attach on reconnect. Public tmux protocol only (`man tmux`, "Control Mode"); never iTerm2
  code (GPL).
- Containers and virtualization (all five runtimes confirmed by the owner, 2026-11-26): list and open shells in Docker and Podman containers
  (`ps`, `exec -it`), LXC and Incus (`incus`/`lxc exec`), libvirt (`virsh console`), Proxmox
  (`pct enter`, `qm terminal`), locally and over SSH. CLIs only. Reuses the `docker` module
  crate (it already parses `docker ps`); its module id stays `docker` for config compatibility.
- AI harness integration (owner, 2026-11-26): Claude Code, Codex, OpenCode, Gemini CLI, pi coding
  agent (pi-mono) and the DeepSeek harness (`deepseek-ai/deepseek-harness`, its TUI); Aider is
  dropped. Binary names, install and update commands and hooks are verified from each tool's
  official docs at implementation time and recorded with their source; unknowns show "not
  available". Features:
  - detect installed harnesses and their versions;
  - install and update through each harness's official installer command, run in a visible tab
    only after the user confirms, never silently;
  - launch profiles in the current directory;
  - connect to DuskTerm's `mcp-server`: the command shown with Copy and Run after confirmation;
    harness config files are never edited silently;
  - usage, stats and notifications from what each harness officially offers (hooks, statusline
    JSON, `notify` commands, plugin events, OSC 9/777) and the mcp-server bridge: notifications
    as DuskTerm notices or system notifications, usage in a panel and as stats-bar items
    (tokens, cost, session time where reported, else "not available");
  - "acceleration", opt-in per profile and documented: higher CPU and I/O priority for the
    harness process (nice/ionice on Linux, priority class on Windows; a refusal is shown, never
    escalated), optional memory limits, the harness process's CPU, RAM and network in the stats
    bar, and local cache env (`NODE_COMPILE_CACHE`, npm and pip cache dirs, a RAM-backed tmp dir
    where available). DuskTerm's own fast, light rendering is the rest, measured in the
    optimization round.
  The module is off by default and costs nothing while disabled; every install, update and
  priority change is visible and confirmed.

## Left to the builder

- Widget internals of the multi-line text area, the diff layout, the stats bar layout (Tabby's
  status-line look where it has one).
- Package-managed detection on Linux (paths under `/usr` or `/opt` owned by root, or listed by
  `dpkg -S` / `rpm -qf`), as long as the "notify only" fallback holds.
- Exact `mcp add` syntax per harness: verify against each harness's `--help` at implementation
  time and pin it in tests.
- Where a step names "Tabby wording", the builder copies it from `reference/tabby` and its
  `it-IT.po`.
