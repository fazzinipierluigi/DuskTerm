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
- tmux control mode (tmux windows and panes mapped to DuskTerm tabs and splits): a later option.
- API clients for Docker, Podman, Incus, libvirt or Proxmox: the CLIs only.
- A real release signing key and a public update feed: they wait for the public repository.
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

### B. Partial features

- UI themes: Tabby at the reference commit ships one theme, "Follow the color scheme". DuskTerm
  adds Tabby's Theme dropdown with that theme (default) plus fixed themes whose chrome does not
  follow the terminal scheme ("Dusk", "Dusk Light"). Planner call: the owner may rename or drop
  the fixed themes.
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
- AI: a real provider test. Controller call: Ollama in Docker with a small model
  (`qwen2.5:0.5b`) through the OpenAI-compatible provider, as an integration test that is
  skipped when Ollama is not reachable. No paid API key.

### C. Updater and plugin installer

Updater (module `updater`, PARITY row, Phase 8). Approaches:

1. **Signed feed from a configurable URL (chosen).** A JSON manifest with `version` and per-target
   entries `{url, sha256, size}`, plus a detached ed25519 signature of the manifest bytes. Works
   with any static host once the repository exists, and testable now with a local HTTP feed.
2. Check-only until the repository exists (notify, no install). Cheaper, but the benchmark would
   not contain the install path and the code would be written twice.

Rules of the chosen approach:

- Public key embedded in the binary. Controller call: a development key pair is generated at
  implementation time, the private key lives in git-ignored `.private/`, never committed; the
  owner rotates to the real key at release.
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
- The repository holds `plugin.toml` and a prebuilt `plugin.wasm`; nothing is built or run from
  it. Manifest and component are validated (loaded in the WASM host) before install.
- The manifest gains an `api` version (integer, `1` today; a missing field reads as `1`), so the
  next phase's public API can evolve without breaking installed plugins.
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
- tmux (controller call on depth): list, attach and create sessions locally and over SSH, offered
  as profile selector and palette entries. Public tmux CLI only (`tmux ls -F`, `attach -t`,
  `new -s`).
- Containers and virtualization: list and open shells in Docker and Podman containers
  (`ps`, `exec -it`), LXC and Incus (`incus`/`lxc exec`), libvirt (`virsh console`), Proxmox
  (`pct enter`, `qm terminal`), locally and over SSH. CLIs only. Reuses the `docker` module
  crate (it already parses `docker ps`); its module id stays `docker` for config compatibility.
- AI harness integration (controller call on depth): detect Claude Code (`claude`), Codex CLI
  (`codex`), Gemini CLI (`gemini`), Aider (`aider`) and OpenCode (`opencode`) on `PATH`; launch
  profiles per harness in the current directory; a one-click "Connect to DuskTerm" that shows
  and copies the exact command for that harness to add DuskTerm's `mcp-server` (`duskterm mcp`),
  and runs it only after the user confirms. Harness config files are never edited silently.

## Left to the builder

- Widget internals of the multi-line text area, the diff layout, the stats bar layout (Tabby's
  status-line look where it has one).
- Package-managed detection on Linux (paths under `/usr` or `/opt` owned by root, or listed by
  `dpkg -S` / `rpm -qf`), as long as the "notify only" fallback holds.
- Exact `mcp add` syntax per harness: verify against each harness's `--help` at implementation
  time and pin it in tests.
- Where a step names "Tabby wording", the builder copies it from `reference/tabby` and its
  `it-IT.po`.
