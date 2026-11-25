# SSH Gaps and the Rest of Phase 7 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close Tabby's SSH gaps (agent, agent forwarding, jump hosts, X11, prompts, login scripts on Telnet and serial), then finish Phase 7 (module settings UIs, mcp-server, background, WASM host, quake), in the owner's order of 2026-11-25. The Windows build comes last, before the release.

**Architecture:** SSH features live in `crates/modules/ssh` (library, russh 0.65) with config in `dt-config`, import in `tabby-import` and UI in `apps/duskterm` (profile editor, `ssh.rs`). Each SSH option follows Tabby's profile key and is imported. Phase 7 modules follow the existing module pattern (`dt-module-api`, a cargo feature, off by default unless Tabby has it on).

**Tech Stack:** Rust, GPUI (vendored), russh 0.65 (`keys::agent` client and server), tokio current-thread runtime per connection, Docker real-key flows in `spikes/baseline/`.

**Spec:** `docs/superpowers/specs/2026-11-21-phase-0-design.md`, `docs/PARITY.md` (rows marked todo or in-progress), owner decisions in `docs/AUTONOMOUS-DECISIONS.md` ("Owner decisions (2026-11-25 morning review)").

## Global Constraints

- Interface 1:1 with Tabby; Tabby's wording wins; every new string translated in `duskterm-it-IT.po`.
- Budgets: idle anonymous memory ≤ 35 MB, binary ≤ 60 MB, disabled module ~0 (no threads, allocations or UI).
- No `unwrap`/`expect` outside tests, clippy pedantic, `thiserror` in libraries, `tracing`, no telemetry.
- Never copy kitty or iTerm2 code. Tabby is MIT: behavior and wording may follow it.
- Commit only after `verify.sh` passes, as a separate command from any heredoc.
- Secrets never in config, logs or commits; agent sockets and X11 cookies are never stored.

## Review Focus

- `SSH_AUTH_SOCK` unset or pointing to a dead socket: agent auth fails with a clear message and falls back to the next method under Auto.
- A jump host that itself needs a password or is unknown: its host key prompt and password come first, for the jump host's own target.
- A jump host chain that loops (A jumps through B, B through A): refused with a message, no hang.
- X11 forwarding without a local X server (`DISPLAY` unset): the session opens, X11 is skipped with a notice.
- An agent-forwarding request from the server when forwarding is off: the channel is refused.

---

### Task 1: SSH agent authentication

**Files:**
- Modify: `crates/modules/ssh/src/client.rs` (`SshAuth`, `authenticated`)
- Modify: `apps/duskterm/src/ssh.rs` (auth choice from `dt_config::SshAuth::Agent` and Auto)
- Test: `crates/modules/ssh/tests/client.rs`

**Interfaces:**
- Produces: `SshAuth::Agent { socket: PathBuf }`; `pub fn agent_socket() -> Option<PathBuf>` (reads `SSH_AUTH_SOCK`).

- [x] **Step 1:** Test `agent_auth_logs_in`: start russh's agent server on a temp unix socket holding the test key, connect with `SshAuth::Agent`, assert one successful auth on the test server.
- [x] **Step 2:** Test `dead_agent_socket_is_reported`: a socket path that does not exist gives `SshError::Agent(_)`.
- [x] **Step 3:** Implement: list the agent's identities, try each with `authenticate_publickey_with` through the agent signer.
- [x] **Step 4:** App: profile auth Agent uses `agent_socket()`; Auto tries the agent before asking a password when the socket exists. Editor's Agent choice enabled.
- [x] **Step 5:** verify.sh, commit.

### Task 2: SSH agent forwarding (`agentForward`)

**Files:** `dt-config` `SshProfile.agent_forward: bool`; `client.rs` (request `auth-agent-req@openssh.com`, accept `auth-agent@openssh.com` channels and pipe them to the agent socket); editor toggle "Agent forwarding"; import of `agentForward`.

- [x] **Step 1:** Test `forwarded_agent_answers_the_server`: test server opens an agent channel after login; assert it reads the identities list through it.
- [x] **Step 2:** Test `agent_channel_refused_when_off`.
- [x] **Step 3:** Implement, import, editor toggle, remove "agent forwarding" from the import's skipped list.
- [x] **Step 4:** verify.sh, commit.

### Task 3: Jump hosts (`jumpHost`)

**Files:** `dt-config` `SshProfile.jump_host: Option<String>` (profile id); `client.rs` `SshConfig.jump: Option<Box<SshConfig>>` connecting through `channel_open_direct_tcpip` and `client::connect_stream`; `apps/duskterm/src/ssh.rs` resolves the chain, asks host key and password for each hop in order; editor dropdown "Jump host" listing SSH profiles; import of `jumpHost`.

- [x] **Step 1:** Test `connects_through_a_jump_host`: two test servers, the target reachable only through the jump's direct-tcpip; assert both auths and shell output.
- [x] **Step 2:** Test `jump_chain_loop_is_refused` on the app's chain resolver (`fn jump_chain(config, id) -> Result<Vec<ProfileConfig>, JumpError>`).
- [x] **Step 3:** Implement library, resolver, UI, import; flow step in `phase4_ssh.sh` through a jump.
- [x] **Step 4:** verify.sh, flow, commit.

### Task 4: X11 forwarding (`x11`)

**Files:** `SshProfile.x11: bool`; `client.rs` sends `x11-req` with a random cookie and maps opened `x11` channels to the local display socket (`/tmp/.X11-unix/X<n>` or TCP `6000+n`), replacing the fake cookie with the local one read from `xauth list $DISPLAY`; editor toggle "X11 forwarding"; import.

- [x] **Step 1:** Test `x11_channel_reaches_local_display`: a fake X server on a unix socket; the test server opens an x11 channel; assert bytes flow and the cookie is rewritten.
- [x] **Step 2:** Test `x11_without_display_is_skipped`.
- [x] **Step 3:** Implement, UI, import; verify.sh, commit.

### Task 5: Keyboard-interactive prompts

**Files:** `client.rs` passes prompts it cannot answer with the saved password to a callback; `apps/duskterm/src/ssh.rs` shows Tabby's prompt panel (one field per prompt, echo per prompt).

- [x] **Step 1:** Test `otp_prompt_is_answered_by_the_callback` with a test server asking "Verification code:".
- [x] **Step 2:** Implement and add a flow step; verify.sh, commit.

### Task 6: Login scripts on Telnet and serial (already done before this plan; checked 2026-11-25)

**Files:** `dt-config` `TelnetProfile.login_scripts`, `SerialProfile.login_scripts`; `apps/duskterm/src/telnet.rs`, `serial.rs` wrap their sinks with `login_tee::wrap`; editor Login scripts page for both kinds; import.

- [x] **Step 1:** Flow step in `connections.sh`: Telnet login script answers the test server's prompt.
- [x] **Step 2:** Implement, verify.sh, commit.

### Task 7: Settings UIs for quick-cmds, highlight and title-control

**Files:** `apps/duskterm/src/settings/sections/modules.rs` (new): each module's page under Plugins → module, editing its `module_settings` table: quick commands (name, text, append Enter), highlight rules (pattern, regex, colors), title rules (prefix, suffix, max length).

- [x] **Step 1:** Flow `module_settings_ui.sh`: add a quick command, a highlight rule and a title rule from the UI; assert the config tables.
- [x] **Step 2:** Implement; verify.sh, commit.

### Task 8: `mcp-server` module

**Files:** `crates/modules/mcp-server` (stdio and local socket MCP server exposing the AI module's tools with the same approval card); feature `mcp-server`, off by default.

- [x] **Step 1:** Test: JSON-RPC `initialize`, `tools/list`, `tools/call run_command` waiting for approval.
- [x] **Step 2:** Implement; verify.sh, commit.

### Task 9: `background` module

**Files:** `crates/modules/background`; terminal background image with opacity, as Tabby's `terminal.background` "image"; Appearance row enabled.

- [x] **Step 1:** Flow step: set an image, screenshot check of a known pixel.
- [x] **Step 2:** Implement; verify.sh, commit.

### Task 9b: Tabby custom color schemes and known hosts (owner's office config, 2026-11-25)

**Files:** `dt-config` `appearance.custom_color_schemes` (name, foreground, background, cursor, 16 colors); theme lookup searches them before the built-in list; Color scheme page lists them; `tabby-import` reads `terminal.customColorSchemes` and `ssh.knownHosts` (Tabby's base64 SHA-256 `digest` becomes `SHA256:<digest without padding>` in `known_hosts`).

- [x] **Step 1:** Tests: import of a custom scheme selected as `colorScheme`; `knownHosts` digest conversion and merge without duplicates.
- [x] **Step 2:** Implement, flow check on the Color scheme page, verify.sh, commit.

### Task 10: WASM plugin host

**Files:** `crates/dt-wasm-host` (wasmtime, component model per ADR), feature `wasm`; plugins list under Plugins → Installed.

- [x] **Step 1:** Test: load a tiny component exporting `on-output`, call it, assert result; disabled host costs no threads.
- [x] **Step 2:** Implement; binary size and idle memory measured; verify.sh, commit.

### Task 11: `quake` dropdown window

> **Handoff (2026-11-25, session stopped by the owner to save tokens):** work in progress is
> uncommitted in the tree: `apps/duskterm/src/quake.rs` (X11 dock and global grab via `x11rb`,
> `dock_rect` + chord tests), `dt-config` `Appearance.dock*` and `Dock`, the `toggle-window`
> action (Ctrl-Space, Tabby's), Window page "Docking" fields, Tabby import of `dock*` (test
> `docking_is_imported` passes), app wiring (`sync_quake` in render, `run_action`). It compiles;
> verify.sh has not run yet. Owner decision: X11 now; Windows and macOS with their builds
> (macOS included, owner 2026-11-25); GNOME Wayland shows the option and minimizes only.
> Next: run verify.sh, write `spikes/baseline/quake_ui.sh` (config dock=top, hotkey F12;
> check geometry with `xdotool getwindowgeometry`, F12 hides with `--onlyvisible` empty, F12
> shows again), update the `pages_follow_tabbys_order` test for the Docking rows, commit.
> Continue with subagents (owner request).

**Files:** `apps/duskterm/src/quake.rs`; X11 global hotkey (Tabby's `toggle-window`), dock to the top edge; Wayland: documented limitation (no global hotkeys).

- [x] **Step 1:** Flow on X11: hotkey shows and hides the docked window.
- [x] **Step 2:** Implement; verify.sh, commit.

### Task 12: Optimization round and report

- [x] **Step 1:** Release build, all flows, idle anonymous memory, binary size, `cargo deny`. Find why `settings_ui.sh` fails at random under load since the preview and module pages (slower frames on llvmpipe?), with hotpath.
- [x] Update docs/PARITY.md, the benchmarks doc and a report for the owner (closing and hiding this plan moves to after Task 13, done by the controller).

### Task 13: Windows benchmark kit (owner request, 2026-11-25)

Last step before the deploy (owner, 2026-11-25): only once the product is complete and comparable.
The owner runs it on the office PC (weak, managed) and on his Windows laptop, to choose
optimizations, check compatibility and above all pick the build method.

**Files:** `xtask/src/winkit.rs` (`cargo xtask win-kit`), `bench/windows/run.ps1`,
`bench/windows/README.md`; an instrumented build: features `hotpath,hotpath-alloc` plus a
`bench-telemetry` feature that logs memory (private, working set), CPU, GPU adapter and frame
times to a local JSONL file only (never sent anywhere; off in normal builds).

- [ ] **Step 1:** Decide how the `.exe` is built without a public CI: cross-compile from Linux
  (`x86_64-pc-windows-msvc` with `cargo-xwin`, or `-gnu` with mingw; GPUI's DirectX shaders must
  compile without `fxc.exe`), or a `build.ps1` that builds on the laptop. Build each candidate
  and record size and what failed.
- [ ] **Step 2:** `run.ps1` levels Low, Medium, High, Extreme: tabs (1/5/20/50), splits, modules
  off/on one by one (RAM delta per module), large output (`cat`-like 10/100/500 MB), many
  short commands, scrollback fill, resize storm; startup to first prompt (cold and warm), idle
  RAM after each level, machine load (CPU, RAM, GPU) sampled during the run.
- [ ] **Step 3:** One result file per machine (`duskterm-bench-<machine>-<date>.json` plus a
  readable summary): hardware, Windows version, GPU and renderer, build variant, every
  measurement with min/median/p95, failures and logs. No personal data (no user name, host
  names or paths in the file).
- [ ] **Step 4:** `cargo xtask win-kit` builds the zip; dry-run the PowerShell logic on Linux
  (pwsh in the container) for syntax and the result schema; commit.
