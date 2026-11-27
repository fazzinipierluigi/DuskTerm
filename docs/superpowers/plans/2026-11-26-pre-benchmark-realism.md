# Pre-benchmark Realism Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the Windows benchmark package contain what the real product will hold: Pageant and the remaining serial features, every `in-progress` PARITY row finished, the self-updater, a git installer for WASM plugins, and the four backlog plugins; then rebuild the kits.

**Architecture:** Each feature lives where its siblings already do: SSH in `crates/modules/ssh`, config in `dt-config` (additive fields, schema v1), Tabby import in `tabby-import`, UI in `apps/duskterm`. New modules follow `dt-module-api` (a cargo feature, `default_enabled: false`, added to `apps/duskterm/tests/module_isolation.rs`). Pure logic (agent choice, serial line editing, manifests, pack parsing, `/proc` parsing, CLI argument building) sits in library crates with unit tests; the app wires it and Docker flows in `spikes/baseline/` prove it end to end.

**Tech Stack:** Rust, vendored GPUI, russh 0.65 (`AgentClient::connect_pageant`, exec channels), serial2, `dt-http` (ureq), `ed25519-dalek` 3 and `sha2` (already in `Cargo.lock`), `flate2` and `sha1` (already in `Cargo.lock`), wasmtime (`dt-wasm-host`), the `duskterm-smoke` Docker harness.

**Spec:** `docs/superpowers/specs/2026-11-26-pre-benchmark-realism-design.md`; rows marked `todo` or `in-progress` in `docs/PARITY.md`; `docs/BACKLOG.md`.

## Global Constraints

- Budgets: idle **anonymous memory** (`Anonymous` in `smaps_rollup`) target ≤ 35 MB, with code pages (`Private_Clean`) reported beside it, per-tab ≤ 6 MB, disabled module ~0, cold start ≤ 150 ms, latency ≤ 8 ms, idle CPU ~0%, 500 MB `cat` within 1.5× Alacritty, binary ≤ 60 MB.
- Retained code: `clippy::pedantic`, no `unwrap`/`expect` outside tests, `thiserror` in libraries, `anyhow` in apps, `tracing`, no telemetry.
- Disabled modules must cost no threads, allocations or UI. Every new module is off by default and listed in `module_isolation.rs`.
- License: MIT. Never copy or translate kitty or iTerm2 code (GPL). Tabby (MIT, `reference/tabby`) is the behavior and wording reference; Tabby's wording wins; every new string is in the catalog (`tabby-it-IT.po` when Tabby has it, else `duskterm-it-IT.po`).
- Code, identifiers, commits and technical docs in English. Italian only for owner reports.
- Work on `develop`. No remote, no push.
- Ask before: irreversible on-disk formats, product dependencies over 1 MB or with their own runtime, budget changes. A step that would need one says **needs owner OK** and stops there instead of choosing.
- `verify.sh` must print `verify: ok` before each commit; commit as a separate command from any heredoc.
- End-to-end flows use the Docker `duskterm-smoke` harness in `spikes/baseline/`. Never run benchmarks on the owner's visible desktop.
- Windows-only code compiles in the gnu cross build: `cargo check -p duskterm --target x86_64-pc-windows-gnu` inside image `duskterm-wincross-gnu` (`bench/windows/cross`), called "Windows check" below.
- Secrets never in config, logs or commits; the updater's private key only in git-ignored `.private/`.

## Review Focus

- An install, update or uninstall that fails halfway (bad pack, network cut, rename error) leaves no half-installed plugin and the previous version intact: Tasks 14, 15, 16.
- A download that is truncated, oversized or swapped after a valid manifest never replaces the binary, and the running binary still starts: Task 12.
- A serial port unplugged while the readline prompt holds unsent text: reconnect restores the port and the line is not sent twice: Tasks 2, 3.
- A remote host without `/proc` (BSD, macOS, a network switch) or a dropped SSH connection under the stats bar: "not available", no error loop, no retry storm: Tasks 17, 18.
- The config editor saving text that parses as TOML but breaks the schema (unknown version, wrong types): refused with "Invalid syntax", the file untouched: Task 5.

---

## Block A: Pageant and serial

### Task 1: Agent source choice and Pageant

**Files:**
- Modify: `crates/dt-config/src/schema.rs` (`SshSettings.agent_type`, `agent_path`)
- Modify: `crates/modules/ssh/src/client.rs` (`AgentSource`, `choose_agent`, `agent_login`, agent forwarding)
- Modify: `apps/duskterm/src/ssh.rs`, `apps/duskterm/src/settings/sections/pages.rs` (SSH page rows "Agent type", "Agent pipe path", Windows only, as Tabby's `sshSettingsTab.component.pug:34-51`)
- Modify: `crates/modules/tabby-import/src/plan.rs` (`ssh.agentType`, `ssh.agentPath`)
- Test: `crates/modules/ssh/tests/client.rs`, `crates/modules/tabby-import/tests/plan.rs`

**Interfaces:**
- Produces: `dt_config::AgentType { Auto, Pageant, Pipe }` (serde `auto`, `pageant`, `pipe`, default `Auto`); `SshSettings.agent_path: Option<String>`.
- Produces: `pub enum AgentSource { Socket(PathBuf), NamedPipe(PathBuf), Pageant }`; `pub const WINDOWS_OPENSSH_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";`
- Produces: `pub fn choose_agent(kind: AgentType, path: Option<&str>, env_socket: Option<PathBuf>, pipe_exists: bool, pageant_running: bool) -> Option<AgentSource>`; `pub fn agent_source(settings: &SshSettings) -> Option<AgentSource>` (probes, replaces `agent_socket()` at its call sites).
- Produces: `SshAuth::Agent { source: AgentSource }`; `SshConfig.agent_forward: Option<AgentSource>`.

- [x] **Step 1: Write the failing test** `agent_choice_follows_tabby`: env socket set wins for every kind (`Some(Socket(p))`); `Auto` with pipe → `NamedPipe(WINDOWS_OPENSSH_PIPE)`; `Auto`, no pipe, Pageant running → `Pageant`; `Auto`, nothing → `None`; `Pipe` with `Some("\\\\.\\pipe\\x")` → `NamedPipe` of that path; `Pipe` with `None` → default pipe; `Pageant` → `Pageant`. Plus `agent_type_is_imported`: Tabby `ssh: {agentType: pageant, agentPath: null}` → `AgentType::Pageant`, `agent_path == None`.
- [x] **Step 2: Run** `cargo test -p dt-mod-ssh agent_choice_follows_tabby` and `cargo test -p dt-mod-tabby-import agent_type_is_imported`. Expected: FAIL, `choose_agent` and `AgentType` not found.
- [x] **Step 3: Implement** the config fields, `choose_agent`, `agent_source` (on Windows: pipe probe by opening it, `EBUSY`-equivalent counts as present, Pageant probe through `PageantStream::new()`; elsewhere: env socket only), `agent_login` connecting per source (`connect_uds`, `connect_named_pipe`, `connect_pageant`), agent forwarding through the same source, the two SSH page rows and the import. Under Auto with no agent, the notice is Tabby's "Agent auth selected, but no running Agent process is found".
- [x] **Step 4: Run** the two tests, the existing `dead_agent_socket_is_reported` and `agent_auth_logs_in`. Expected: PASS. Run the Windows check. Expected: no errors.
- [x] **Step 5: Commit** `feat(ssh): Pageant and Tabby's agent type on Windows` after `verify: ok`.

### Task 2: Serial input and output modes

**Files:**
- Modify: `crates/modules/serial/src/lib.rs` (new `input.rs` for the line editor)
- Modify: `crates/dt-config/src/schema.rs` (`SerialProfile` fields), `apps/duskterm/src/serial.rs` (stop hard-coding `Cr`/`Text`), profile editor serial page, `tabby-import` (`options.inputMode`, `outputMode`, `inputNewlines`, `outputNewlines`)
- Test: `crates/modules/serial/tests/serial.rs`, `crates/modules/tabby-import/tests/plan.rs`

**Interfaces:**
- Produces in `dt-mod-serial` (no serde there): `pub enum InputMode { Normal, LocalEcho, Readline, ReadlineHex }`; existing `OutputMode { Text, Hexdump }`; `pub enum NewlineConversion { None, ImplicitCr, ImplicitLf }` for Tabby's `inputNewlines`/`outputNewlines`.
- Produces in `dt-config`: `SerialInputMode`, `SerialOutputMode`, `SerialNewlines` with Tabby's serde values (absent/`null` → normal, `local-echo`, `readline`, `readline-hex`; `text`, `hex`; `implicit_cr`, `implicit_lf`), mapped to the serial crate's enums in `apps/duskterm/src/serial.rs`.
- Produces: `pub struct LineEditor`; `LineEditor::new(mode: InputMode) -> Self`; `fn feed_terminal(&mut self, bytes: &[u8]) -> Fed` where `pub struct Fed { pub to_port: Vec<u8>, pub to_screen: Vec<u8> }`; `fn before_output(&mut self) -> Vec<u8>` (clears the prompt line) and `fn after_output(&mut self) -> Vec<u8>` (redraws `> ` or `hex> ` plus the pending text); `pub fn parse_hex_line(line: &str) -> Result<Vec<u8>, SerialError>`.
- Produces: `SerialConfig.input: InputMode`, `input_newlines`, `output_newlines`; `SerialProfile.input_mode`, `output_mode`, `input_newlines`, `output_newlines` (all `#[serde(default)]`).

- [x] **Step 1: Write the failing tests** `readline_sends_whole_lines` (feed `b"ab\x7fc\r"` → `to_port == b"ac\n"`, nothing sent before `\r`, `to_screen` echoes); `readline_hex_parses_tokens` (`parse_hex_line("0x41 42  4344") == Ok(vec![0x41,0x42,0x43,0x44])`, `parse_hex_line("zz")` is `Err`); `local_echo_echoes_with_crlf` (`b"a\r"` → `to_screen == b"a\r\n"`, `to_port == b"a\r"`); `prompt_moves_below_output` (`before_output()` starts with `\r` and clears the line, `after_output()` ends with `"> ac"` when `ac` is pending); `serial_modes_are_imported` (Tabby `inputMode: readline-hex`, `outputMode: hex`, `inputNewlines: implicit_cr` map to the new enums).
- [x] **Step 2: Run** `cargo test -p dt-mod-serial` and the import test. Expected: FAIL, types not found.
- [x] **Step 3: Implement** the editor (backspace, Ctrl-U, Enter; Tabby's prompts `> ` and `hex> `), newline conversion on both sides as Tabby's `replaceNewlines`, `SerialSession` using the editor and conversions, the profile fields, editor rows with Tabby's labels, the import. Invalid hex shows a red service line and sends nothing.
- [x] **Step 4: Run** the tests. Expected: PASS. Add a `connections.sh` step: a pty-backed serial profile in `readline-hex` sends `41 42` and the peer reads `AB`.
- [x] **Step 5: Commit** `feat(serial): Tabby's input modes and newline conversion` after `verify: ok`.

### Task 3: Serial automatic reconnect

**Files:**
- Modify: `crates/modules/serial/src/lib.rs` (`Reconnect`), `apps/duskterm/src/serial.rs`, `apps/duskterm/src/pane.rs` (serial session end path)
- Test: `crates/modules/serial/tests/serial.rs`

**Interfaces:**
- Consumes: `SerialSession::open`, `LineEditor` (Task 2).
- Produces: `pub struct Backoff`; `Backoff::new() -> Self`; `fn next_delay(&mut self) -> Duration` (1 s, 2 s, 4 s, 8 s, then 10 s); `fn reset(&mut self)`. The pane shows Tabby's "Port opened" on success and a "Reconnecting in N s" service line while waiting; the retry is a GPUI timer, not a thread, and stops when the tab closes.

- [x] **Step 1: Write the failing tests** `backoff_doubles_to_ten_seconds` (delays `[1,2,4,8,10,10]` s; `reset()` returns to 1 s) and `reconnects_when_port_returns` (open on a pty symlink, remove it, the sink gets `exited`; recreate the symlink to a new pty; a reopen through the same `SerialConfig` succeeds and bytes flow; the pending readline text is not sent twice).
- [x] **Step 2: Run** `cargo test -p dt-mod-serial`. Expected: FAIL, `Backoff` not found.
- [x] **Step 3: Implement** `Backoff` and the app's retry loop on session end for serial panes (manual "Reconnect" stays). The PARITY row "Serial auto-reconnect" becomes `done`; "Serial readline and hex input" too.
- [x] **Step 4: Run** the tests. Expected: PASS. Flow step in `connections.sh`: unplug (remove the socat pty), plug back within 5 s, assert "Port opened" twice on screen.
- [x] **Step 5: Commit** `feat(serial): automatic reconnect with backoff` after `verify: ok`.

### Task 3b: Reconnect toolbar, menu and hotkeys (owner, 2026-11-26)

Tabby evidence: `tabby-ssh/src/components/sshTab.component.pug:1-26`, `tabby-telnet/src/components/telnetTab.component.pug:1-8`, `tabby-serial/src/components/serialTab.component.pug:1-21`, `tabby-terminal/src/tabContextMenu.ts:94-125` (`ReconnectContextMenu`), hotkeys in `tabby-ssh/src/config.ts:16`, `tabby-telnet/src/config.ts:7`, `tabby-serial/src/config.ts:10`.

**Files:**
- Create: `apps/duskterm/src/connection_bar.rs` (Tabby's terminal toolbar for connection panes)
- Modify: `apps/duskterm/src/pane.rs` (connection state, bar reveal on hover at the top, pin), `apps/duskterm/src/tab_menu.rs` ("Disconnect", "Reconnect"), `crates/dt-core/src/default_hotkeys.rs` and `commands.rs` (the three restart actions, unbound), `apps/duskterm/src/workspace.rs` (`reconnect` reached from all three entry points), `tabby-import` (the three hotkeys)
- Test: unit tests in `connection_bar.rs`, `crates/dt-core/tests/` hotkey tests, `spikes/baseline/connections.sh`, `phase4_ssh.sh`

**Interfaces:**
- Consumes: `Workspace::reconnect(pane, window, cx)` (existing, covers SSH, Telnet, serial), `Workspace::reconnect_ssh` (existing), `Backoff` (Task 3; a manual reconnect calls `reset()`).
- Produces: `pub(crate) enum ConnState { Open, Closed, Connecting }`; `pub(crate) fn bar_label(profile: &Profile) -> Option<String>` (`user@host:port` for SSH, `host:port` for Telnet, `port (baud)` for serial, `None` for local shells); `pub(crate) fn bar_buttons(kind: ConnKind, state: ConnState) -> Vec<BarButton>` with `pub(crate) enum BarButton { Reconnect, Disconnect, Connect, Sftp, Ports }`; `TerminalPane::disconnect(&mut self, cx)` (closes the session by hand: no automatic reconnect afterwards, as Tabby's `isDisconnectedByHand`).
- Produces: actions `restart-ssh-session`, `restart-telnet-session`, `restart-serial-session` (Tabby's ids and labels; no default chord).

- [x] **Step 1: Write the failing tests** `bar_follows_tabby` (SSH open → `[Reconnect, Sftp, Ports]`; Telnet → `[Reconnect]`; serial open → `[Disconnect, Reconnect]`; serial closed → `[Connect]`; local shell → no bar); `labels_follow_tabby` (`bar_label` exact strings for the three kinds); `disconnect_by_hand_does_not_auto_reconnect` (a pane with `SessionEnd::Reconnect` closed through `disconnect` stays closed); `restart_hotkeys_exist_unbound` (the three ids are in the commands list with no default chord) and `restart_hotkeys_are_imported`.
- [x] **Step 2: Run** `cargo test -p duskterm connection_bar` and the hotkey tests. Expected: FAIL.
- [x] **Step 3: Implement** the bar (status dot green or red, label, buttons; revealed on hover at the top edge, "Pin" keeps it shown, stored per window as Tabby's `pinTerminalToolbar`), the tab menu entries with Tabby's "Disconnect" and "Reconnect" notices, the hotkey actions acting on the focused pane only when it is that kind. Every entry calls the existing reconnect path; no new connection code.
- [x] **Step 4: Run** the tests. Expected: PASS. Flow steps: in `phase4_ssh.sh` kill the server side, click "Reconnect" on the bar, assert a new prompt; in `connections.sh` use the tab menu "Reconnect" on a Telnet tab and "Disconnect" then "Connect" on a serial tab.
- [x] **Step 5: Commit** `feat(connections): Tabby's reconnect bar, menu and hotkeys` after `verify: ok`.

## Block B: Partial features

### Task 4: UI themes

**Files:**
- Modify: `crates/dt-core/src/theme.rs` (fixed themes), `crates/dt-config/src/schema.rs` (`Appearance.theme`), Appearance page in `apps/duskterm/src/settings/sections/pages.rs`, theme resolution in `apps/duskterm/src/app.rs`, `tabby-import` (`appearance.theme`)
- Test: `crates/dt-core/tests/theme.rs` (create if absent), `crates/modules/tabby-import/tests/plan.rs`

**Interfaces:**
- Produces: `pub const FOLLOW_SCHEME: &str = "Follow the color scheme";` `pub struct UiTheme { pub name: String, pub background: u32, pub panel: u32, pub chrome: u32, pub chrome_text: u32, pub muted: u32, pub accent: u32 }` (the chrome tokens only); `pub fn builtin_ui_themes() -> &'static [UiTheme]` ("Dusk", "Dusk Light"; provisional colors, copied from today's dusk chrome and its light counterpart, not tuned).
- Produces: `pub fn ui_theme(name: &str, custom: &[UiTheme], scheme: &Scheme, dark: bool) -> Theme` — `FOLLOW_SCHEME` returns `Theme::dusk().with_scheme(scheme)` as today; a built-in or custom name returns its fixed chrome with the terminal colors (`ansi`, `foreground`, `cursor`, selection) still from `scheme`; custom names are found before built-ins; unknown names fall back to `FOLLOW_SCHEME`. Task 4 passes `custom = &[]`; Task 4b fills it.
- Produces: `Appearance.theme: String` (default `FOLLOW_SCHEME`).

- [x] **Step 1: Write the failing tests** `fixed_theme_keeps_chrome_across_schemes` (two different schemes give equal `chrome` and `panel` under `"Dusk"`, different `ansi`); `follow_scheme_is_todays_theme` (equals `Theme::dusk().with_scheme(s)`); `unknown_theme_falls_back`; `theme_is_imported` (Tabby `appearance.theme: Follow the color scheme` → same; an unknown plugin theme name → `FOLLOW_SCHEME` with a skipped-item note).
- [x] **Step 2: Run** the tests. Expected: FAIL, `ui_theme` not found.
- [x] **Step 3: Implement** the function, the field, the Theme dropdown on the Appearance page in Tabby's position, the import. `appearance.css` is recorded as won't-do in PARITY (no CSS in GPUI).
- [x] **Step 4: Run** the tests. Expected: PASS. Flow step in `settings_ui.sh`: pick "Dusk Light", screenshot the tab bar pixel, assert it differs from the scheme background.
- [x] **Step 5: Commit** `feat(appearance): Tabby's theme picker with fixed themes` after `verify: ok`.

### Task 4b: Custom UI themes from files (owner, 2026-11-26)

**Files:**
- Create: `crates/dt-core/src/ui_themes.rs` (file loading), `docs/ui-themes.md` (every key, its type and an example file)
- Modify: `apps/duskterm/src/file_watch.rs` (also watch `<config dir>/themes/`), Theme dropdown on the Appearance page, `apps/duskterm/src/app.rs` (pass the loaded themes to `ui_theme`)
- Test: `crates/dt-core/tests/ui_themes.rs`, `spikes/baseline/settings_ui.sh`

**Interfaces:**
- Consumes: `UiTheme`, `ui_theme` (Task 4); the existing watcher and its self-write and `ACCESS_OPEN` guards.
- Produces: `pub fn themes_dir() -> PathBuf` (`<config dir>/themes`); `pub fn load_ui_themes(dir: &Path) -> (Vec<UiTheme>, Vec<ThemeFileError>)` (one `*.toml` per theme, sorted by name; a missing directory gives two empty lists); `pub struct ThemeFileError { pub file: PathBuf, pub message: String }`.
- File keys: `version = 1`, `name`, and the six tokens as `"#RRGGBB"`; a missing token takes the "Dusk" value (dark) or "Dusk Light" value (light, chosen by `base = "light"`). Documented in `docs/ui-themes.md`.

- [x] **Step 1: Write the failing tests** `theme_file_loads` (fixture file → exact `UiTheme`); `broken_file_is_reported_and_others_load` (one bad color and one bad TOML next to a good file → one theme, two errors naming the files); `missing_tokens_take_the_base` (`base = "light"` with only `accent` set); `unknown_version_is_refused`; `custom_name_wins_over_builtin`.
- [x] **Step 2: Run** `cargo test -p dt-core --test ui_themes`. Expected: FAIL.
- [x] **Step 3: Implement** loading, the dropdown listing custom themes after the built-ins, a notice per broken file (through the catalog), live reload: a change in the directory reloads the themes and repaints, with no reload loop.
- [x] **Step 4: Run** the tests. Expected: PASS. Flow step in `settings_ui.sh`: write a theme file into the container's themes directory, assert it appears in the dropdown; select it; edit its `chrome` color and assert the tab bar pixel changes without a restart.
- [x] **Step 5: Commit** `feat(appearance): custom UI themes from files` after `verify: ok`.

### Task 5: In-app config file editor

**Files:**
- Create: `apps/duskterm/src/text_area.rs` (multi-line editor view)
- Modify: `apps/duskterm/src/settings.rs` (Config file page), `crates/dt-config/src/store.rs` (validation entry point)
- Test: `crates/dt-config/tests/store.rs`, unit tests in `text_area.rs`, `spikes/baseline/settings_ui.sh`

**Interfaces:**
- Produces: `pub fn validate_text(text: &str) -> Result<Config, ConfigError>` in `dt-config` (TOML parse, then `Config` deserialize, then version check; error message carries line and column); `pub fn save_text(path: &Path, text: &str) -> Result<(), ConfigError>` (validates, writes a temp file, renames).
- Produces: `pub(crate) struct TextArea` with `new(text: &str, cx)`, `text() -> String`, `set_text`, and a `TextAreaEvent::Changed` event; supports typing, Enter, Backspace/Delete, arrows, Home/End, PageUp/PageDown, selection with Shift, copy, cut, paste, scrolling.

- [x] **Step 1: Write the failing tests** `valid_text_saves_and_reloads` (round trip of `toml::to_string(&Config::default())`); `schema_errors_are_refused` (`version = 99`, `[appearance]\nopacity = "x"` and a broken quote all give `Err`, and `save_text` leaves the file's previous bytes unchanged); text area unit tests `enter_splits_line`, `backspace_joins_lines`, `paste_multiline_moves_cursor_to_end`.
- [x] **Step 2: Run** `cargo test -p dt-config` and `cargo test -p duskterm text_area`. Expected: FAIL.
- [x] **Step 3: Implement** the page as Tabby's `settingsTab.component.pug:141-175`: the text area, "Save and apply" enabled only while `validate_text` passes, a disabled "Invalid syntax" button with the error line otherwise, "Show defaults" showing the read-only defaults beside it, "Show config file". The file watcher's reload after our own save must not loop (reuse the existing self-write guard in `file_watch.rs`).
- [x] **Step 4: Run** the tests. Expected: PASS. Flow step in `settings_ui.sh`: edit `opacity` on the Config file page, save, assert `config.toml` changed and the window applied it; type an invalid line, assert the button reads "Invalid syntax".
- [x] **Step 5: Commit** `feat(settings): edit the config file in the app` after `verify: ok`.

### Task 6: Italian for the remaining notices

**Files:**
- Create: `apps/duskterm/tests/i18n_sources.rs`
- Modify: notice call sites in `apps/duskterm/src` (`ssh.rs::notice`, `vault.rs::notice`, `ai/panel.rs::notice`, service lines, message boxes), `crates/dt-core/i18n/duskterm-it-IT.po`, `tabby-it-IT.po`

**Interfaces:**
- Consumes: `dt_core::i18n::{tr, tr_with}`.

- [x] **Step 1: Write the failing test** `notices_go_through_the_catalog`: scans `apps/duskterm/src/**/*.rs` for string literals passed directly to `notice(`, `service_line(`, `MessageBox::new(` and `.notice(` (a small regex over source text), and asserts the list of literals not wrapped in `tr(`/`tr_with(` is empty, printing each offender as `file:line`.
- [x] **Step 2: Run** `cargo test -p duskterm --test i18n_sources`. Expected: FAIL listing the English notices.
- [x] **Step 3: Implement**: wrap each, take Tabby's msgid and Italian where Tabby has the string, else add it to `duskterm-it-IT.po`; `every_duskterm_entry_is_translated` stays green.
- [x] **Step 4: Run** the test and `cargo test -p dt-core --test i18n`. Expected: PASS. `i18n_ui.sh` gains a step that triggers one SSH notice with `language = "it-IT"` and checks the Italian text.
- [x] **Step 5: Commit** `fix(i18n): every notice in Italian` after `verify: ok`. PARITY row "Interface languages" becomes `done`.

### Task 7: Continuous output logging (`save-output`)

**Files:**
- Modify: `crates/modules/save-output/src/lib.rs` (new `log.rs`), `apps/duskterm/src/pane.rs` (output tap), tab menu and palette, the save-output settings page in `module_pages.rs`
- Test: `crates/modules/save-output/tests/log.rs`

**Interfaces:**
- Produces: `pub const START_LOG: &str = "save-output.start-log";` `pub const STOP_LOG: &str = "save-output.stop-log";`
- Produces: `pub struct OutputLog`; `OutputLog::create(dir: &Path, tab_title: &str, now: SystemTime) -> io::Result<Self>` (file name `<title>-<YYYY-MM-DD_HH-MM-SS>.log`, title made safe for the file system); `fn write(&mut self, bytes: &[u8]) -> io::Result<()>` (strips escape sequences, keeps text and newlines, buffered); `fn flush(&mut self) -> io::Result<()>`; `fn path(&self) -> &Path`.
- Produces: settings `module_settings["save-output"]`: `log_dir` (default `<data dir>/logs`), `auto_log` (bool, default false).

- [x] **Step 1: Write the failing tests** `log_strips_escapes` (`b"\x1b[31mred\x1b[0m\r\nok\n"` → file text `"red\nok\n"`); `escape_split_across_writes` (CSI split over two `write` calls still stripped); `unsafe_title_gives_safe_name` (`"a/b:c"` → no `/` or `:` in the name); `flush_on_drop` (dropping the log leaves all bytes on disk).
- [x] **Step 2: Run** `cargo test -p dt-mod-save-output`. Expected: FAIL.
- [x] **Step 3: Implement** `OutputLog`; the pane holds `Option<OutputLog>` and writes from the existing output path (no new thread; flush on a 1 s GPUI timer only while a log is open); palette and tab menu "Start logging" / "Stop logging"; `auto_log` starts it for new tabs; a stopped log shows its path in a notice.
- [x] **Step 4: Run** the tests. Expected: PASS. Flow step in `module_settings_ui.sh`: start logging, `echo hi`, stop, assert the log file holds `hi`.
- [x] **Step 5: Commit** `feat(save-output): continuous logging to a file` after `verify: ok`.

### Task 8: Sync diff dialog and restore page

**Files:**
- Create: `crates/modules/sync-gist/src/diff.rs`
- Modify: `apps/duskterm/src/sync_ui.rs` (conflict dialog, restore list)
- Test: `crates/modules/sync-gist/tests/sync.rs`

**Interfaces:**
- Consumes: `SyncOutcome` conflict variant, `SyncEngine::snapshots()`, `SyncEngine::restore(&Path)`, `Resolution`.
- Produces: `pub enum DiffLine { Same(String), Local(String), Remote(String) }`; `pub fn line_diff(local: &str, remote: &str) -> Vec<DiffLine>` (LCS over lines; no new dependency); `pub fn describe_snapshot(path: &Path) -> Option<SystemTime>`.

- [x] **Step 1: Write the failing tests** `diff_marks_changed_lines` (`"a\nb\nc"` vs `"a\nx\nc"` → `[Same a, Local b, Remote x, Same c]`); `identical_texts_are_all_same`; `restore_replaces_config` (restore an older snapshot through the engine, the returned `Config` equals it).
- [x] **Step 2: Run** `cargo test -p dt-mod-sync-gist`. Expected: FAIL, `line_diff` not found.
- [x] **Step 3: Implement** `line_diff` and the UI: on conflict the dialog shows both TOML texts (secrets redacted as in the bundle) with changed lines colored, and "Keep local", "Use remote", "Cancel"; the sync page lists snapshots newest first with "Restore" and a confirmation.
- [x] **Step 4: Run** the tests. Expected: PASS. Flow against the local fake Gist server: force a conflict, assert the dialog lists the changed key, choose "Use remote", assert `config.toml`.
- [x] **Step 5: Commit** `feat(sync): diff dialog on conflict and restore page` after `verify: ok`. PARITY `sync-gist` becomes `done`.

### Task 9: Tabby vault and keychain passwords from the Import page

**Files:**
- Modify: `apps/duskterm/src/import.rs` (a "Passwords" step), reuse `apps/duskterm/src/import_keychain.rs` logic as functions callable from the UI
- Test: `apps/duskterm/tests/import_cli.rs` (shared functions), `spikes/baseline/import_ui.sh`

**Interfaces:**
- Consumes: `tabby_import::{keychain_lookups, decrypt_vault, move_secrets, StoredVault, MoveReport}`.
- Produces: `pub(crate) fn import_tabby_vault(stored: &StoredVault, passphrase: &str, target: &mut Vault) -> Result<MoveReport, ImportError>`; `pub(crate) fn import_keychain(config: &Config, target: &mut Vault) -> MoveReport` (the CLI calls the same functions).

- [x] **Step 1: Write the failing tests** `wrong_tabby_passphrase_is_reported` (gives `ImportError` and moves nothing); `vault_import_reports_counts` (fixture vault with two secrets → `MoveReport` counts 2); the CLI tests stay green.
- [x] **Step 2: Run** `cargo test -p duskterm --test import_cli`. Expected: FAIL, functions not found.
- [x] **Step 3: Implement** the UI step after the preview: a passphrase field when Tabby's config holds a vault, an "Import keychain passwords" button when lookups exist, the report in Tabby's wording; the DuskTerm vault must be unlocked first (reuse the vault prompt).
- [x] **Step 4: Run** the tests. Expected: PASS. `import_ui.sh` step: fixture Tabby vault, enter passphrase, assert the DuskTerm vault holds the secret (through `duskterm vault list` in the container).
- [x] **Step 5: Commit** `feat(import): Tabby vault and keychain passwords from the UI` after `verify: ok`.

### Task 9b: Remove settings that cannot apply (owner, 2026-11-26)

Owner: "Rimuovi le opzioni inutili nelle impostazioni come il css personalizzato, non usando tecnologie web per svilupparlo non ha senso". Today `apps/duskterm/src/settings_model.rs` lists 24 `unsupported(...)` rows shown disabled.

**Files:**
- Modify: `apps/duskterm/src/settings_model.rs` (the `unsupported` rows), `apps/duskterm/src/settings/sections/*.rs` if they reference removed rows, `docs/PARITY.md` (rows marked won't-do say "not shown in settings")
- Test: `settings_model` unit tests, `spikes/baseline/settings_ui.sh`

**Interfaces:**
- Produces: `pub(crate) enum Unsupported { Never, OtherPlatform(Platform), NotYet }` classifying each row; `pub(crate) fn shown(row: &Field, platform: Platform) -> bool`.
- Controller rule: `Never` (no meaning in DuskTerm: web technology, Electron, devtools, a second renderer — e.g. "Custom CSS", "Frontend", "Debugging") is removed from the pages entirely; `OtherPlatform` rows are shown only on that platform (e.g. "WinSCP path" only on Windows; rows Task 1 made real are no longer `unsupported`); `NotYet` (a feature that is planned or in this plan) stays disabled with its note. The report lists every one of the 24 rows with its class.

- [x] **Step 1: Write the failing tests** `no_web_only_rows` (no page lists "Custom CSS", "Frontend", "Debugging"); `windows_rows_only_on_windows` (`shown` false for "WinSCP path" on Linux, true on Windows); `every_unsupported_row_is_classified` (each remaining `unsupported` row has a class).
- [x] **Step 2: Run** `cargo test -p duskterm settings_model`. Expected: FAIL.
- [x] **Step 3: Implement** the classification and the filtering; the settings search and Tab navigation skip removed rows; no catalog entries are deleted if other code still uses them.
- [x] **Step 4: Run** the tests and `settings_ui.sh`. Expected: PASS; the Appearance page no longer shows "Custom CSS".
- [x] **Step 5: Commit** `fix(settings): drop rows that cannot apply to DuskTerm` after `verify: ok`.

### Task 9c: Window and tab spacing (owner, 2026-11-26)

Owner: "Gestiamo meglio gli spazi della finestra, il prompt è attaccato al bordo della finestra e rischia di essere illeggibile, idem per i tab". Check Tabby's spacing (`reference/tabby`: terminal container padding in the terminal styles, tab sizes in `tabby-core` theme SCSS) and match it.

**Files:**
- Modify: `crates/dt-config/src/schema.rs` (`TerminalSettings.padding`), `apps/duskterm/src/pane.rs` and the terminal element (inset the grid, keep cell math and mouse hit-testing correct), the tab bar in `apps/duskterm/src/chrome.rs`/`workspace.rs` (horizontal padding of tab titles, gap from the window edge and the window buttons), Appearance/Terminal settings page (a "Padding" row), `tabby-import` if Tabby has a matching key
- Test: unit tests for the grid size from the pane size with padding, mouse cell mapping with padding; `spikes/baseline/settings_ui.sh` (screenshot pixel checks: the first text column starts at least `padding` px from the pane edge; tab title text starts inside its tab with Tabby's inset)

**Interfaces:**
- Produces: `TerminalSettings.padding: f32` (pixels on each side, `#[serde(default)]`, default = Tabby's visual inset, clamped 0–40); `pub fn grid_size(pane: Size<Pixels>, cell: Size<Pixels>, padding: f32) -> (u16, u16)` in the module that computes rows and columns today; mouse-to-cell mapping subtracts the padding.

- [x] **Step 1: Write the failing tests** `padding_shrinks_the_grid` (a 800×600 pane with 10×20 cells and padding 8 gives `(78, 29)`); `mouse_maps_inside_padding` (a click at x = padding + 15 maps to column 1; a click inside the padding maps to column 0, never negative); `padding_is_clamped_and_defaults`.
- [x] **Step 2: Run** the tests. Expected: FAIL.
- [x] **Step 3: Implement** the padding (background still fills the whole pane, selection and cursor drawn inside), the tab bar spacing, the settings row; PTY resize uses the padded grid.
- [x] **Step 4: Run** the tests and the flow. Expected: PASS. Take before/after screenshots into the flow output for the owner.
- [x] **Step 5: Commit** `feat(appearance): terminal padding and tab spacing as Tabby` after `verify: ok`.

### Task 9d: Custom tab color with a color picker (owner, 2026-11-26)

Owner: "per i tab mettiamo un set di colori e un'opzione per sceglierlo personalizzato con un color picker". Today the tab menu "Color" opens a palette with Tabby's 7 `TAB_COLORS` (`apps/duskterm/src/tab_menu.rs`).

**Files:**
- Create: `apps/duskterm/src/color_picker.rs` (a small GPUI view: saturation/value square, hue strip, a hex field, a preview swatch, "Apply" and "Cancel")
- Modify: `apps/duskterm/src/tab_menu.rs` (keep the preset set, add "Custom…" as the last entry; the current custom color shows as selected), the palette/overlay wiring in `workspace.rs`, the profile editor's tab color field if it exists (same picker), catalog entries
- Test: unit tests in `color_picker.rs`, `spikes/baseline/settings_ui.sh` or a tab-menu flow

**Interfaces:**
- Produces: `pub(crate) fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32` and `pub(crate) fn rgb_to_hsv(rgb: u32) -> (f32, f32, f32)`; `pub(crate) fn parse_hex(text: &str) -> Option<u32>` (`#RRGGBB` or `RRGGBB`, case-insensitive); `pub(crate) struct ColorPicker` emitting `ColorPickerEvent::{Picked(u32), Cancelled}`.
- Tab colors stay the strings stored today (`#RRGGBB`), so saved sessions and Tabby import keep working; a custom color is any valid `#RRGGBB`. The picker opens on the tab's current color, or on the accent color when the tab has none. Keyboard: arrows move in the square, Shift+arrows move the hue, Enter applies, Escape cancels.

- [x] **Step 1: Write the failing tests** `hsv_round_trip` (pure red, green, blue, white, black and `#3A7BD5` survive `rgb_to_hsv` then `hsv_to_rgb` within 1 per channel); `hex_parsing` (`"#3a7bd5"`, `"3A7BD5"` ok; `"#3a7bd"`, `"zzzzzz"`, `""` → `None`); `custom_entry_is_last` (the tab color items are the 7 presets then "Custom…").
- [x] **Step 2: Run** `cargo test -p duskterm color_picker`. Expected: FAIL.
- [x] **Step 3: Implement** the picker (drawn with GPUI quads/gradients; no new dependency), the "Custom…" entry, applying the color to the tab and saving it as today.
- [x] **Step 4: Run** the tests. Expected: PASS. Flow step: open the tab menu, "Color", "Custom…", type `#3A7BD5` in the hex field, Enter, assert the tab's color pixel.
- [x] **Step 5: Commit** `feat(tabs): custom tab color with a color picker` after `verify: ok`.

### Task 9e: Window controls per platform (owner, 2026-11-26)

With client-drawn decorations, the window buttons sit flush in the right corner on Windows and Linux, and in the left corner on macOS with macOS style and order (close, minimize, zoom traffic lights). Task 9c's tab-bar end inset applies only to tabs and the settings gear, never to the window controls.

**Files:**
- Modify: `apps/duskterm/src/chrome.rs` (window buttons), `apps/duskterm/src/tab_bar.rs` (the inset excludes the controls; on macOS the tabs start after the traffic lights)
- Test: unit tests in `chrome.rs`, `spikes/baseline/settings_ui.sh` (or the chrome flow)

**Interfaces:**
- Consumes: Task 9c's tab-bar inset.
- Produces: `pub(crate) enum Os { Windows, Linux, MacOs }` with `Os::current()` by cfg; `pub(crate) enum Side { Left, Right }`; `pub(crate) enum Order { MinMaxClose, CloseMinZoom }`; `pub(crate) enum Style { Flat, TrafficLights }`; `pub(crate) fn controls_layout(os: Os) -> (Side, Order, Style)` (Windows and Linux → `(Right, MinMaxClose, Flat)`; macOS → `(Left, CloseMinZoom, TrafficLights)`).

- [x] **Step 1: Write the failing tests** `windows_controls_right_flat`, `linux_controls_right_flat`, `macos_controls_left_traffic_lights` (exact tuples); `inset_skips_controls` (the tab-bar layout model: the close button's right edge equals the window width, while the last tab and the gear keep Task 9c's inset).
- [x] **Step 2: Run** `cargo test -p duskterm controls_layout`. Expected: FAIL.
- [x] **Step 3: Implement** the layout and the macOS traffic-light buttons (round 12 px close, minimize, zoom in macOS colors, glyphs on hover), behind `cfg(target_os = "macos")` for the macOS path. No macOS run is available: the macOS path is compiled only (`cargo check --target aarch64-apple-darwin` if the toolchain target is installed, else recorded as unchecked).
- [x] **Step 4: Run** the tests. Expected: PASS. Flow pixel check on Linux: with `frame = thin`, the close button's hover color reaches the last pixel column of the window (x = width − 1) and no tab pixel lies right of the controls.
- [x] **Step 5: Commit** `feat(chrome): window controls per platform` after `verify: ok`.
- [x] **Step 6 (bug, owner 2026-11-27): Root cause** of the native Windows title bar and frame in the benchmark kit, with evidence in `.superpowers/sdd/2026-11-27-windows-chrome/`.
- [x] **Step 7: Write the failing tests** for the per-platform chrome policy (Windows hides the system title bar and uses hit-test areas; Linux and macOS unchanged). Run: FAIL.
- [x] **Step 8: Implement** (GPUI Windows patch: client decorations and `request_decorations`; chrome hit-test areas for drag and window controls; no client resize strips on Windows). Run the tests: PASS.
- [x] **Step 9: Windows check** in `duskterm-wincross-gnu` and a Wine run before and after the fix.
- [x] **Step 10: Commit** `fix(windows): custom window chrome on Windows` after `verify: ok`.

### Task 10: Removed (owner, 2026-11-26)

The real AI provider test (Ollama) is out of this plan: the owner runs it himself when he has time. Do not reintroduce it. Task numbers after it are unchanged.

## Block C: Updater and plugin installer

### Task 11: Update manifest and signature

**Files:**
- Modify: `crates/modules/updater/Cargo.toml`, `crates/modules/updater/src/lib.rs` (create `manifest.rs`)
- Create: `xtask/src/updater.rs` (`cargo xtask updater-keygen --name dev|release`, `cargo xtask updater-sign --key dev|release <manifest>`)
- Create: `docs/updater-manifest.md` (every required and optional key, its type and what it must contain; an example manifest; how the signature is computed and verified; the one-line switch to the release key)
- Modify: `xtask/src/release_check.rs` (fails while the embedded key is the development key)
- Test: `crates/modules/updater/tests/manifest.rs`, fixtures in `crates/modules/updater/tests/fixtures/`

**Interfaces:**
- Produces: `pub struct UpdateManifest { pub version: Version, pub targets: BTreeMap<String, Artifact> }`; `pub struct Artifact { pub url: String, pub sha256: String, pub size: u64 }`; `pub struct Version(u32, u32, u32)` with `FromStr` for exactly `X.Y.Z` (release tags have no `v`) and `Ord`.
- Produces: `pub fn verify_manifest(bytes: &[u8], signature: &[u8; 64], key: &VerifyingKey) -> Result<UpdateManifest, UpdateError>` (verify first, parse after); `pub fn pick(manifest: &UpdateManifest, target: &str, current: Version) -> Option<&Artifact>` (only strictly newer); `pub const TARGET: &str` (`x86_64-pc-windows-msvc`, `x86_64-pc-windows-gnu`, `x86_64-unknown-linux-gnu` by cfg); `pub const DEV_PUBLIC_KEY: [u8; 32]`, `pub const RELEASE_PUBLIC_KEY: [u8; 32]`, `pub const PUBLIC_KEY: [u8; 32] = DEV_PUBLIC_KEY;` (the one line changed before the first release).
- Produces: `pub enum UpdateError` (`thiserror`): `Signature`, `Manifest(String)`, `Http(String)`, `Size`, `Checksum`, `Io(io::Error)`, `NotWritable`, `PackageManaged`.
- Signature file: `<manifest url>.sig`, 64 raw bytes, ed25519 over the exact manifest bytes. Format approved (owner, 2026-11-26) on condition that `docs/updater-manifest.md` documents every key.

- [x] **Step 1: Write the failing tests** `good_signature_parses`; `tampered_manifest_is_refused` (one byte changed → `Err(Signature)`, parse never attempted); `wrong_key_is_refused`; `never_downgrades` (`pick` with current `1.2.0` and manifest `1.1.9` → `None`; `1.2.0` → `None`; `1.10.0` → `Some`); `version_needs_three_parts` (`"v1.2.0"` and `"1.2"` are `Err`).
- [x] **Step 2: Run** `cargo test -p dt-mod-updater`. Expected: FAIL.
- [x] **Step 3: Implement** with `ed25519-dalek` 3.0.0 (already in `Cargo.lock` through russh; check `cargo tree -d` shows no second copy) and `serde_json`. `updater-keygen` writes `.private/updater-<name>.key` (mode 600) and prints only the public key bytes, for `DEV_PUBLIC_KEY` and `RELEASE_PUBLIC_KEY`; it refuses to overwrite an existing key. Generate both pairs now. Private key bytes never appear in output, logs, test names or reports. Confirm `.private/` is in `.gitignore` and `git status` shows no key. Write `docs/updater-manifest.md`; add the release check `release_key_is_embedded` (fails while `PUBLIC_KEY == DEV_PUBLIC_KEY`). The owner's report says the release private key must be backed up offline.
- [x] **Step 4: Run** the tests and `cargo test -p xtask release_key_is_embedded` (expected: the check reports "development key embedded" today, and the test asserts exactly that). Expected: PASS. Check that the example manifest in `docs/updater-manifest.md` parses with `verify_manifest` (a doc test or a test reading the fenced block).
- [x] **Step 5: Commit** `feat(updater): signed manifest, documented format and both keys` after `verify: ok` (the commit holds public keys only).

### Task 12: Download, verify and replace

**Files:**
- Create: `crates/modules/updater/src/apply.rs`
- Test: `crates/modules/updater/tests/apply.rs` (local `TcpListener` feed, as `crates/modules/ai/tests/providers.rs`)

**Interfaces:**
- Consumes: `Artifact`, `UpdateError` (Task 11), `dt_http::Client::get`.
- Produces: `pub fn download(client: &Client, artifact: &Artifact, dir: &Path) -> Result<PathBuf, UpdateError>` (streams to a temp file in `dir`, stops past `size`, checks size then SHA-256, deletes the temp file on any error); `pub enum ApplyPlan { ReplaceInPlace, RenameAside, NotifyOnly(UpdateError) }`; `pub fn plan_for(exe: &Path) -> ApplyPlan`; `pub fn apply(exe: &Path, new: &Path) -> Result<(), UpdateError>`; `pub fn cleanup_old(exe: &Path)` (removes `<exe>.old` left by a Windows update).

- [x] **Step 1: Write the failing tests** `good_download_passes`; `truncated_download_fails` (server sends `size - 1` bytes → `Err(Size)`, no file left in `dir`); `oversized_download_stops` (server sends more → `Err(Size)` without reading past `size + 1`); `wrong_checksum_fails` (→ `Err(Checksum)`, nothing left); `apply_rename_aside_keeps_old` (on a temp "exe": after `apply`, `<exe>.old` holds the old bytes and `<exe>` the new; `cleanup_old` removes `.old`); `read_only_binary_is_notify_only` (Linux: a non-writable file → `NotifyOnly(NotWritable)`); `system_path_is_package_managed` (`/usr/bin/duskterm` → `NotifyOnly(PackageManaged)`).
- [x] **Step 2: Run** `cargo test -p dt-mod-updater --test apply`. Expected: FAIL.
- [x] **Step 3: Implement**: Windows uses `RenameAside` (rename the running exe to `.old`, move the new file in, on failure rename back); Linux uses `ReplaceInPlace` (rename over, same directory) when the file and its directory are user-writable and not package-managed (path under `/usr` or `/opt`, or `dpkg -S`/`rpm -qf` knows it), else `NotifyOnly`. The new file keeps the old file's permissions.
- [x] **Step 4: Run** the tests. Expected: PASS. Run the Windows check.
- [x] **Step 5: Commit** `feat(updater): verified download and safe replace` after `verify: ok`.

### Task 13: Updater module, schedule, UI and kit state

**Files:**
- Modify: `crates/modules/updater/src/lib.rs` (module and `due`), `apps/duskterm/Cargo.toml` (feature `updater`, in `default`), `apps/duskterm/src/modules.rs`, a new "Updates" block on the Application settings page, `apps/duskterm/tests/module_isolation.rs`, `xtask/src/winkit.rs` and `bench/windows/run.ps1` (record the updater state)
- Test: `crates/modules/updater/tests/schedule.rs`, `spikes/baseline/updater_ui.sh`

**Interfaces:**
- Consumes: Tasks 11 and 12.
- Produces: `pub const CHECK: &str = "updater.check";` module id `updater`, `default_enabled: false` until the public feed exists; settings `module_settings["updater"]`: `url` (default empty = disabled), `check_on_start` (default true), `last_check` (Unix seconds).
- Produces: `pub fn due(last_check: Option<u64>, now: u64) -> bool` (true when never checked or ≥ 86 400 s ago); `pub enum CheckResult { UpToDate, Available(Version), Disabled }`.
- Produces: the kit's result JSON field `"updater": {"enabled": bool, "url_set": bool, "checked": bool}`.

- [x] **Step 1: Write the failing tests** `checks_at_most_daily` (`due(None, t)`; `!due(Some(t), t + 86_399)`; `due(Some(t), t + 86_400)`); `empty_url_is_disabled` (check returns `Disabled` without any HTTP call); `module_isolation` gains the updater (no thread, no allocation while off).
- [x] **Step 2: Run** `cargo test -p dt-mod-updater --test schedule` and `cargo test -p duskterm --test module_isolation`. Expected: FAIL.
- [x] **Step 3: Implement**: the check runs off the UI thread once on start when enabled, due and the URL is set; the palette's "Check for updates" runs it on demand; "Update available" offers "Download and restart" (Windows, Linux writable) or a notice with the release URL (`NotifyOnly`); `cleanup_old` runs at start. Settings: switch, URL, "Check for updates" button, last check time. The kit writes the updater state field; `win-kit check` validates it.
- [x] **Step 4: Run** the tests. Expected: PASS. `updater_ui.sh`: a local signed feed (dev key) serving a "newer" copy of the binary; click "Check for updates", download, restart, assert the new process prints the new version and `.old` is gone on the second start (Linux path).
- [x] **Step 5: Commit** `feat(updater): daily check, manual check and settings` after `verify: ok`. PARITY `updater` becomes `done (feed disabled until the public repository)`.

### Task 14: Git smart-HTTP fetch client

**Files:**
- Create: `crates/dt-git-fetch/` (`Cargo.toml`, `src/lib.rs`, `src/pktline.rs`, `src/pack.rs`, `src/objects.rs`)
- Test: `crates/dt-git-fetch/tests/fetch.rs`, `crates/dt-git-fetch/tests/fixtures/make_repos.sh` (builds the fixture repos with the test-only `git` CLI and serves them through `git http-backend` behind a small local CGI shim in the test)

**Interfaces:**
- Consumes: `dt_http::Client` (`get`, plus a POST with a binary body and `Git-Protocol: version=2`; add `pub fn post_bytes(&self, url: &str, headers: &[(&str, &str)], body: &[u8], limit: u64) -> Result<Vec<u8>, HttpError>` if `dt-http` has none).
- Produces: `pub enum RefSpec { LatestTag, Named(String) }` (a branch, a tag or a full commit id); `pub struct Fetched` (the commit's objects, in memory) with `pub fn commit(&self) -> [u8; 20]`, `pub fn reference(&self) -> &str` (the resolved ref name) and `pub fn file(&self, path: &str) -> Result<Vec<u8>, GitError>` (walks commit → trees → blob for a `/`-separated path; refuses `..`, absolute paths and symlinks; checks each object id it uses); `pub fn fetch(client: &Client, url: &str, spec: &RefSpec, limit: u64) -> Result<Fetched, GitError>` (one round trip for refs, one for the pack; nothing written to disk). The installer reads `plugin.toml` first, then the `entry` path it declares, from the same `Fetched`; `pub enum GitError` (`thiserror`): `Http(String)`, `Protocol(String)`, `RefNotFound(String)`, `MissingFile(String)`, `Corrupt(String)`, `IdMismatch`, `TooLarge`, `SshUrl`.
- Uses `flate2` and `sha1`, both already in `Cargo.lock` (gpui, russh): check `cargo tree -d` shows no new copy. Any new crate over 1 MB: **needs owner OK**.
- Latest tag: the highest `X.Y.Z` tag (an optional leading `v` accepted for third-party repos), else `HEAD`.

- [x] **Step 1: Write the failing tests** `fetches_files_at_latest_tag` (fixture with tags `0.1.0`, `0.2.0`; `commit()` is the `0.2.0` commit; `file("plugin.toml")` and `file("build/hello.wasm")` equal the working tree's bytes); `resolves_named_branch_and_commit`; `delta_pack_is_resolved` (a fixture whose pack holds `OFS_DELTA` and `REF_DELTA` objects, forced with `git repack -adf --depth=50` and a thin pack; files equal the working tree); `missing_ref_is_refused` (`Err(RefNotFound)`); `missing_file_is_refused` (`file("plugin.wasm")` absent → `Err(MissingFile("plugin.wasm"))`); `path_escape_is_refused` (`file("../x")` and `file("/etc/passwd")` → `Err`); `corrupt_pack_is_refused` (the shim truncates the pack → `Err(Corrupt)`); `id_mismatch_is_refused` (the shim flips one byte of an object → `Err(IdMismatch)` or `Err(Corrupt)`); `ssh_url_is_refused` (`git@host:x/y.git` → `Err(SshUrl)`); `oversized_pack_stops` (`limit` exceeded → `Err(TooLarge)`). Each test also asserts that the temp directory given as the process's working directory stays empty.
- [x] **Step 2: Run** `cargo test -p dt-git-fetch`. Expected: FAIL.
- [x] **Step 3: Implement** pkt-line framing; `ls-refs` with `peel` and `ref-prefix refs/tags/`, `refs/heads/`, `HEAD`; `fetch` with `want <id>`, `deepen 1`, `no-progress`, `done`; sideband demultiplexing; pack header and object parsing (types 1–4, 6, 7), zlib inflate per object, delta application with bounds checks, SHA-1 of `"<type> <len>\0" + body` checked against every id the walk uses; commit → trees → the asked blobs. All in memory, capped by `limit`.
- [x] **Step 4: Run** the tests. Expected: PASS. Run the Windows check (the crate has no platform code).
- [x] **Step 5: Commit** `feat(plugins): minimal git smart-HTTP v2 fetch` after `verify: ok`.

### Task 15: Plugin manifest and install with confirmed permissions

**Files:**
- Create: `crates/dt-wasm-host/src/install.rs`, `docs/plugin-manifest.md` (every required and optional key, its type and what it must contain; an example; which facts DuskTerm writes in `install.toml` and which stay in the user's config)
- Modify: `crates/dt-wasm-host/src/lib.rs` (`Manifest` keys, granted permissions in `LoadedPlugin::allows`), `plugins/hello/plugin.toml` (all keys), `plugins/README.md`
- Test: `crates/dt-wasm-host/tests/install.rs` (local `git http-backend` fixtures from Task 14 holding the `hello` plugin)

**Interfaces:**
- Consumes: `fetch`, `Fetched::{commit, reference, file}`, `RefSpec`, `GitError` (Task 14); `read_manifest`, `LoadedPlugin::load`, `PluginHost`.
- Produces: everything the author declares lives in `plugin.toml` (controller ruling, owner 2026-11-26): `Manifest { pub id: String, pub name: String, pub version: String, pub api: u32, pub entry: String, pub permissions: Vec<Permission>, pub description: String, pub homepage: Option<String>, pub min_duskterm: Option<String> }`. Defaults for existing manifests: `id = name`, `api = 1`, `entry = "plugin.wasm"`. `id` is `[a-z0-9-]{1,64}` and names the install directory; `entry` is a relative path without `..`; `api > PLUGIN_API` or `min_duskterm` above the running version → `PluginError::Manifest("needs a newer DuskTerm")`. `pub const PLUGIN_API: u32 = 1;`
- Produces: `pub struct InstallState { pub url: String, pub reference: String, pub commit: String, pub installed_at: u64 }` — the only file DuskTerm writes about a plugin, `<root>/<id>/install.toml`; `pub fn read_install_state(dir: &Path) -> Option<InstallState>` (absent for hand-copied plugins).
- Produces: `pub struct Candidate { pub manifest: Manifest, pub state: InstallState, staged: PathBuf }`; `pub fn prepare(host: &PluginHost, client: &Client, root: &Path, url: &str, spec: &RefSpec) -> Result<Candidate, InstallError>` (fetch, read `plugin.toml`, then its `entry`, write the manifest, the component at its `entry` path and `install.toml` into `<root>/.staging-<random>/`, validate by loading); `pub fn commit(candidate: Candidate, root: &Path) -> Result<PathBuf, InstallError>` (one rename to `<root>/<id>`; refuses an existing id); `impl Drop for Candidate` removes the staging directory.
- Produces: granted permissions stay in the user's config, `module_settings["plugin:<id>"].granted = [...]` (the user's choice, never in the plugin's files); `LoadedPlugin::load(host, dir, granted: &[Permission])` and `allows` returns true only for permissions both requested and granted.
- SSH git URLs: if `git` is on `PATH` (`git.exe` on Windows), clone with `--depth 1` into the staging directory; else `InstallError::NeedsHttps` with "Use the repository's HTTPS URL".
- The manifest keys and `install.toml` are the stable layout the public module API phase builds on; any change after this task needs a migration.

- [x] **Step 1: Write the failing tests** `installs_from_a_git_url` (dir `<root>/hello` holds `plugin.toml`, the component at its `entry` and `install.toml` whose commit equals the fixture's tag commit); `bad_manifest_leaves_nothing`, `missing_wasm_leaves_nothing`, `bad_component_leaves_nothing` (a `.wasm` that is not a component), `missing_ref_leaves_nothing`, `entry_escape_leaves_nothing` (`entry = "../x.wasm"`) (each: `Err`, and `root` lists no entries); `newer_api_is_refused` (`api = 2`); `newer_min_duskterm_is_refused`; `only_granted_permissions_apply` (requested `terminal-input` and `terminal-output`, granted `terminal-output` → `allows(TerminalInput) == false`); `old_hello_manifest_still_loads` (only `name`, `version`, `description`, `permissions` → `id == "hello"`, `api == 1`, `entry == "plugin.wasm"`); `docs_example_parses` (the example in `docs/plugin-manifest.md` parses with `read_manifest`).
- [x] **Step 2: Run** `cargo test -p dt-wasm-host --test install`. Expected: FAIL.
- [x] **Step 3: Implement** as above and write `docs/plugin-manifest.md`. The engine is created only for validation and dropped after; nothing runs at idle when no plugin is enabled.
- [x] **Step 4: Run** the tests and the existing `dt-wasm-host` tests. Expected: PASS.
- [x] **Step 5: Commit** `feat(plugins): documented manifest and install from a git repository` after `verify: ok`.

### Task 16: Plugin update, uninstall and UI

**Files:**
- Modify: `crates/dt-wasm-host/src/install.rs`, `apps/duskterm/src/plugins.rs`, the Plugins settings page (`settings/sections/module_pages.rs`), palette
- Test: `crates/dt-wasm-host/tests/install.rs`, `spikes/baseline/wasm_ui.sh`

**Interfaces:**
- Consumes: Task 15.
- Produces: `pub fn prepare_update(host: &PluginHost, client: &Client, root: &Path, id: &str) -> Result<Candidate, InstallError>` (re-fetches `install.toml`'s URL at the latest tag, or the same branch); `pub fn permission_changes(old: &Manifest, new: &Manifest) -> (Vec<Permission>, Vec<Permission>)` (added, removed); `pub fn commit_update(candidate: Candidate, root: &Path) -> Result<(), InstallError>` (renames the old directory to `.old-<id>`, the staged one in, then removes `.old-<id>`; on failure renames back); `pub fn uninstall(root: &Path, data_dir: &Path, id: &str, remove_data: bool) -> Result<(), InstallError>`.
- Palette: "Plugins: Install from repository", "Plugins: Update <name>", "Plugins: Uninstall <name>".

- [x] **Step 1: Write the failing tests** `update_shows_permission_changes` (fixture tag `0.2.0` adds `terminal-input` → added `[TerminalInput]`); `failed_update_keeps_old_version` (the update's pack is corrupt → `Err`, `<root>/hello/plugin.toml` still says `0.1.0`, no `.staging-*` or `.old-*` left); `uninstall_keeps_data_unless_asked` (data dir survives with `remove_data = false`, is gone with `true`; config entries `plugin:hello` removed in both).
- [x] **Step 2: Run** `cargo test -p dt-wasm-host --test install`. Expected: FAIL.
- [x] **Step 3: Implement** the functions and the UI: an "Install from URL" field with an optional ref, a confirmation card with name, version, source URL, commit and per-permission checkboxes (all unchecked by default), list rows with "Update" and "Uninstall", a second confirmation for plugin data. Fetch runs off the UI thread with a spinner and can be cancelled.
- [x] **Step 4: Run** the tests. Expected: PASS. `wasm_ui.sh` step: serve the fixture over `git http-backend` in the container, install from the field, grant one permission, run its palette command, update, uninstall, assert the plugins directory is empty. Run the Windows check.
- [x] **Step 5: Commit** `feat(plugins): update, uninstall and the Plugins page installer` after `verify: ok`.

## Block D: Backlog plugins

### Task 17: System stats sampling

**Files:**
- Create: `crates/modules/stats/` (`dt-mod-stats`: `lib.rs`, `proc.rs`, `local.rs`, `remote.rs`)
- Test: `crates/modules/stats/tests/proc.rs`, fixtures from a real Linux `/proc`

**Interfaces:**
- Produces: `pub struct Snapshot { pub cpu_busy: u64, pub cpu_total: u64, pub mem_total_kib: u64, pub mem_available_kib: u64, pub disk_total_kib: u64, pub disk_free_kib: u64, pub net_rx: u64, pub net_tx: u64, pub at: Instant }`; `pub struct Stats { pub cpu_percent: f32, pub mem_used_percent: f32, pub disk_used_percent: f32, pub rx_per_s: u64, pub tx_per_s: u64 }`; `pub fn rates(before: &Snapshot, after: &Snapshot) -> Stats` (counter wrap gives 0, not a spike).
- Produces: `pub fn parse_proc(stat: &str, meminfo: &str, net_dev: &str, df: &str) -> Result<Snapshot, StatsError>` (net excludes `lo`); `pub fn local_snapshot() -> Result<Snapshot, StatsError>` (Linux: `/proc` and `statvfs("/")`; Windows: `GetSystemTimes`, `GlobalMemoryStatusEx`, `GetDiskFreeSpaceExW`, `GetIfTable2` through `windows-sys` already in `Cargo.lock` — if the needed features would pull a new crate, **needs owner OK**; sysinfo is not used).
- Produces: `pub const REMOTE_SCRIPT: &str` — `uname -s` then, only on `Linux`, a loop printing `/proc/stat` (first line), `/proc/meminfo`, `/proc/net/dev` and `df -kP /` between `@@dt-stats@@` markers every `$1` seconds; `pub struct RemoteReader`; `RemoteReader::feed(&mut self, bytes: &[u8]) -> Vec<Result<Snapshot, StatsError>>`; `StatsError::NotLinux`.

- [x] **Step 1: Write the failing tests** `proc_fixture_parses` (known fixture → exact `mem_total_kib`, `net_rx` without `lo`); `rates_from_two_snapshots` (busy +50 of total +100 → `cpu_percent == 50.0`; rx +2000 over 2 s → `rx_per_s == 1000`); `counter_wrap_is_zero`; `remote_reader_splits_on_markers` (two samples fed in odd chunk sizes → two `Ok`); `non_linux_remote_is_not_available` (`"Darwin\n"` → `Err(NotLinux)`); `local_snapshot_works_here` (Linux: totals > 0).
- [x] **Step 2: Run** `cargo test -p dt-mod-stats`. Expected: FAIL.
- [x] **Step 3: Implement** as above. No thread and no allocation until a snapshot is asked for.
- [x] **Step 4: Run** the tests. Expected: PASS. Run the Windows check.
- [x] **Step 5: Commit** `feat(stats): local and remote samples` after `verify: ok`.

### Task 18: System stats bar

**Files:**
- Modify: `apps/duskterm/Cargo.toml` (feature `stats`, in `default`), `apps/duskterm/src/modules.rs`, new `apps/duskterm/src/stats_bar.rs`, window layout in `apps/duskterm/src/app.rs`/`chrome.rs`, module settings page, `module_isolation.rs`
- Test: unit tests in `stats_bar.rs`, `spikes/baseline/stats_ui.sh`

**Interfaces:**
- Consumes: Task 17; `SshSession::exec` for the focused SSH pane.
- Produces: module id `stats`, `default_enabled: false`; settings `module_settings["stats"]`: `side` (`top`, `bottom`, `left`, `right`; default `bottom`), `interval_s` (default 2, clamped 1–60), `show` (cpu, ram, disk, net).
- Produces: `pub(crate) enum Source { Local, Remote, Unavailable }` (`Remote` carries the focused pane's SSH session handle, the one `SshSession::exec` is called on); `pub(crate) fn source_for(pane: &Pane) -> Source`; `pub(crate) fn format_stats(stats: &Stats) -> String` (e.g. `CPU 12% · RAM 41% · Disk 63% · ↓ 1.2 MB/s ↑ 20 kB/s`).

- [x] **Step 1: Write the failing tests** `format_is_compact` (exact string for a fixed `Stats`); `source_follows_focus` (local pane → `Local`; SSH pane → `Remote`; telnet or serial → `Unavailable`); `interval_is_clamped`; `module_isolation` gains `stats`.
- [x] **Step 2: Run** `cargo test -p duskterm stats_bar` and `--test module_isolation`. Expected: FAIL.
- [x] **Step 3: Implement**: the bar is laid out on the chosen side, beside the tab bar when they share it; a GPUI timer samples only while the bar is visible and the window is not minimized; switching focus to an SSH pane opens one exec channel with `REMOTE_SCRIPT`, closed on focus change, hide or disable; a remote failure shows "not available" and retries only on the next focus change.
- [x] **Step 4: Run** the tests. Expected: PASS. `stats_ui.sh`: bar on the left, local values visible; focus an SSH tab to the test server, assert the bar changes source; hide the bar and assert no exec channel stays open (server log) and idle CPU stays ~0% over 10 s (`pidstat`).
- [x] **Step 5: Commit** `feat(stats): system stats bar on any side` after `verify: ok`.

### Task 18b: More metrics and a fully customizable stats bar (owner, 2026-11-26)

Owner: "prendiamo più statistiche possibili e l'utente può personalizzarla, se vuole un grafico, il numero, il colore, come ordinarla. Deve essere tutta configurabile a colpi di click o trascinando elementi con un'anteprima real time del risultato finale."

**Files:**
- Modify: `crates/modules/stats` (more metrics in `Snapshot`/`Stats`, `REMOTE_SCRIPT` reads the extra `/proc` files), `apps/duskterm/src/stats_bar.rs` (render items by style), the stats module settings page
- Create: `apps/duskterm/src/stats_editor.rs` (the bar editor view)
- Test: `crates/modules/stats/tests/`, unit tests in `stats_bar.rs`/`stats_editor.rs`, `spikes/baseline/stats_ui.sh`

**Interfaces:**
- Produces in `dt-mod-stats`: `pub enum Metric` with at least `Cpu`, `CpuPerCore`, `Load1`, `Load5`, `Load15`, `Ram`, `Swap`, `Disk`, `DiskRead`, `DiskWrite`, `NetRx`, `NetTx`, `Uptime`, `Processes`, `Temperature` (Linux `/sys/class/hwmon` or thermal zones; "not available" where absent), `Battery` (where present); `pub fn value(stats: &Stats, metric: Metric) -> Option<f64>` and unit/format per metric. Local Linux, local Windows (Win32 equivalents already used, plus `GetPerformanceInfo`/`GetTickCount64`; metrics without a cheap Win32 source are "not available", no new crate over 1 MB) and remote Linux (`/proc/loadavg`, `/proc/uptime`, `/proc/diskstats`, `/proc/stat` per-core lines, `/sys/class/thermal`, `/sys/class/power_supply`).
- Produces in config: `module_settings["stats"].items = [{ metric, style, color, label }]` with `style` one of `number`, `sparkline`, `gauge`, `number+sparkline`; `color` `"#RRGGBB"` or `"auto"` (accent); order = list order. Old configs (Task 18's shape) load unchanged.
- Produces: the editor — on the stats settings page a live preview of the bar on the chosen side, a palette of available metrics to drag into the bar, drag to reorder, click an item to change style, color (reuse Task 9d's `ColorPicker`), label, remove; every change updates the preview immediately and is saved; "Reset to default". Keyboard: Tab through items, arrows to reorder, Enter to edit, Delete to remove.
- Sparklines use a per-source ring buffer of the last 60 samples kept only while the bar is visible.

- [x] **Step 1: Write the failing tests** `every_metric_has_value_or_unavailable` (fixture `/proc` + `/sys` → each `Metric` gives `Some` or documented `None`); `per_core_and_load_parse`; `items_round_trip_and_old_config_loads`; `reorder_moves_item` (editor model: move index 3 → 0); `style_change_updates_preview_model`; `sparkline_points_scale_to_height` (pure function: samples → points within the bar height).
- [x] **Step 2: Run** `cargo test -p dt-mod-stats` and `cargo test -p duskterm stats_`. Expected: FAIL.
- [x] **Step 3: Implement** the metrics, the item rendering (number, sparkline drawn with GPUI quads/path, gauge), and the editor with drag-and-drop and live preview. Disabled module: no thread, no allocation, no UI. Sampling cost stays proportional to the items shown (unused metrics are not read).
- [x] **Step 4: Run** the tests. Expected: PASS. `stats_ui.sh`: open the editor, drag "Load" into the bar, switch CPU to sparkline, change its color, reorder, assert the preview and the real bar match (pixels) and the config holds the new list; idle CPU with 8 items visible stays ~0% (report the value). Windows check.
- [x] **Step 5: Commit** `feat(stats): more metrics and a customizable bar with live preview` after `verify: ok`.

### Task 19: tmux sessions, local and over SSH

**Files:**
- Create: `crates/modules/tmux/` (`dt-mod-tmux`)
- Modify: `crates/modules/ssh/src/client.rs` (`SshConfig.command`), `apps/duskterm/src/ssh.rs` and `pane.rs` (a pane option carrying the remote command), profile selector and palette providers, feature `tmux`, `module_isolation.rs`
- Test: `crates/modules/tmux/src/lib.rs` unit tests, `crates/modules/ssh/tests/client.rs`, `spikes/baseline/tmux_ui.sh`

**Interfaces:**
- Produces: `SshConfig.command: Option<String>` — with `Some`, the session requests a PTY and `exec`s the command instead of `shell`; `PaneOptions.remote_command: Option<String>` (runtime only, not saved in profiles; restored tabs reopen the plain profile).
- Produces: `pub const LIST_ARGS: [&str; 3] = ["ls", "-F", "#{session_name}\t#{session_windows}\t#{session_attached}"];` `pub struct Session { pub name: String, pub windows: u32, pub attached: bool }`; `pub fn parse_ls(output: &str) -> Vec<Session>` ("no server running" → empty); `pub fn attach_args(name: &str) -> Vec<String>` (`attach -t <name>`); `pub fn new_args(name: Option<&str>) -> Vec<String>` (`new -s <name>` or `new`); `pub fn shell_command(args: &[String]) -> String` (POSIX quoting for the SSH command).
- Palette: "tmux: Attach session", "tmux: New session" for local and for the focused SSH tab's host (sessions listed through `SshSession::exec("tmux ls -F …")`); profile selector entries "tmux: <session>" for local sessions.

- [x] **Step 1: Write the failing tests** `ls_output_becomes_sessions` (two lines → names, windows, attached flags; `"no server running on /tmp/tmux-1000/default\n"` → empty); `names_are_quoted` (`shell_command(&attach_args("a b'c"))` == `tmux attach -t 'a b'\''c'`); `exec_with_pty_runs_command` (ssh test server: `SshConfig.command = Some("echo hi")` → output `hi`, then the session exits).
- [x] **Step 2: Run** `cargo test -p dt-mod-tmux` and `cargo test -p dt-mod-ssh exec_with_pty_runs_command`. Expected: FAIL.
- [x] **Step 3: Implement** the module (CLI only, `tmux` missing → "tmux is not installed" notice), `SshConfig.command`, the pane option and the entries. Control mode is Task 19b.
- [x] **Step 4: Run** the tests. Expected: PASS. `tmux_ui.sh`: create a local session from the palette, detach, attach from the selector, assert the session's marker text; same over SSH against the test server with tmux installed.
- [x] **Step 5: Commit** `feat(tmux): list, attach and create sessions` after `verify: ok`.

### Task 4c: The owner's built-in UI themes (owner, 2026-11-26)

The owner supplied eight themes with ten colors each (values in `.superpowers/sdd/2026-11-26-pre-benchmark-realism/owner-themes.md`, to be copied into code and docs): Dusk Raccoon, Light Raccoon, Charcoal, Warm Paper, Deep Raccoon, Shallow Raccoon, Focus Dark, Focus Light. They replace the provisional "Dusk"/"Dusk Light" of Task 4. Names normalized to "Raccoon" spelling (controller call; the owner wrote racoon/raccon/raccoon).

**Files:**
- Modify: `crates/dt-core/src/theme.rs` (`UiTheme` gains `primary`, `success`, `warning`, `error`, `info`; `builtin_ui_themes()` returns the eight), `crates/dt-core/src/ui_themes.rs` (file keys), the chrome/UI code that today hard-codes status colors (notices, connection-bar status dot, validation errors, toggles, focus rings, links, selected tab indicator, buttons), `docs/ui-themes.md`, the Theme dropdown, migration of a saved `"Dusk"`/`"Dusk Light"` name
- Test: `crates/dt-core/tests/theme.rs`, `crates/dt-core/tests/ui_themes.rs`, `spikes/baseline/settings_ui.sh`

**Interfaces:**
- Token mapping (controller call): `background` → window/tab-bar background and chrome; `surface` → panels, cards, menus, palette, settings sidebar; `text` → chrome text; `text muted` → muted text; `accent` → highlights the owner already chose (mint #95FEA2 on dark Dusk Raccoon), selection in lists, active indicators; `primary` → primary buttons, links, focus rings, selected tab indicator; `success`/`warning`/`error`/`info` → status dots, notices, validation and badges. The terminal area still follows the color scheme (Task 4 ruling).
- Theme file format stays `version = 1`: the five new keys are optional and, when missing, are derived from `base` (dark → Dusk Raccoon values, light → Light Raccoon), so existing user files keep working; key `text_muted` (and the older `muted`) accepted.
- Default theme: "Dusk Raccoon" (owner, 2026-11-26) — `Appearance.theme` default changes from `FOLLOW_SCHEME`; configs that saved an explicit theme keep it; a saved `"Dusk"` maps to "Dusk Raccoon", `"Dusk Light"` to "Light Raccoon". Terminal colors stay with the separate color schemes (the owner's imported office schemes), unchanged.

- [x] **Step 1: Write the failing tests** `owner_themes_are_builtin` (eight names, exact hex values from the table for every token); `text_contrast_is_readable` (text on background and on surface ≥ 4.5:1, muted ≥ 3:1, for every built-in theme — report any owner value below these, do not change it silently); `old_names_migrate`; `theme_file_without_semantic_keys_loads` (old 6-token file → derived values); `semantic_colors_follow_theme` (a status dot/notice color under two themes differs as the tables say).
- [x] **Step 2: Run** `cargo test -p dt-core --test theme --test ui_themes`. Expected: FAIL.
- [x] **Step 3: Implement** the tokens, the eight themes, the migration, the docs table, and replace hard-coded status/primary colors in the UI with the theme tokens.
- [x] **Step 4: Run** the tests. Expected: PASS. Flow: select each of the eight themes in settings and save a screenshot per theme for the owner (paths in the report); pixel-check tab bar background and a primary button for two themes.
- [x] **Step 5: Commit** `feat(appearance): the owner's eight built-in UI themes` after `verify: ok`.

### Task 19b: tmux control mode (owner, 2026-11-26)

The owner chose control mode in addition to list, attach and create. Public tmux protocol only (the "Control Mode" section of `man tmux`); never copy or translate iTerm2 code (GPL).

**Files:**
- Create: `crates/modules/tmux/src/control.rs` (notification parser and command encoder), `crates/modules/tmux/src/layout.rs` (tmux layout strings to a split tree), `apps/duskterm/src/tmux_control.rs` (the bridge between a control client and the workspace)
- Modify: `apps/duskterm/src/workspace.rs` and `pane.rs` (panes whose input and output go through the control client), palette ("tmux: Attach in control mode"), `module_isolation.rs`
- Test: `crates/modules/tmux/tests/control.rs`, `crates/modules/tmux/tests/layout.rs`, `spikes/baseline/tmux_ui.sh` (tmux installed in the smoke image)

**Interfaces:**
- Consumes: `SshConfig.command`, `PaneOptions.remote_command`, `shell_command`, `attach_args`, `new_args` (Task 19); the local PTY or the SSH exec channel as the transport.
- Produces: `pub enum Notification { Begin { time: u64, number: u64, flags: u32 }, End { .. }, Error { .. }, Output { pane: u32, data: Vec<u8> }, ExtendedOutput { pane: u32, age_ms: u64, data: Vec<u8> }, WindowAdd(u32), WindowClose(u32), WindowRenamed { window: u32, name: String }, LayoutChange { window: u32, layout: String }, SessionChanged { session: u32, name: String }, SessionRenamed(String), SessionsChanged, WindowPaneChanged { window: u32, pane: u32 }, PaneModeChanged(u32), Exit(Option<String>), Unknown(String) }`; `pub struct ControlParser`; `fn feed(&mut self, bytes: &[u8]) -> Vec<Notification>` (line based, `%output` octal escapes decoded, replies between `%begin` and `%end`/`%error` grouped); never panics on any input.
- Produces: `pub fn command(cmd: ControlCommand) -> Vec<u8>` with `pub enum ControlCommand { SendKeys { pane: u32, bytes: Vec<u8> }, Resize { cols: u16, rows: u16 }, SelectPane(u32), SelectWindow(u32), NewWindow, SplitPane { pane: u32, vertical: bool }, KillPane(u32), Detach, ListWindows }` (`send-keys -H` hex for input, `refresh-client -C <cols>x<rows>`).
- Produces: `pub enum LayoutNode { Pane { id: u32, cols: u16, rows: u16 }, Split { vertical: bool, children: Vec<(LayoutNode, u16)> } }`; `pub fn parse_layout(layout: &str) -> Result<LayoutNode, TmuxError>` (checksum prefix checked).
- Mapping: one tmux window = one DuskTerm tab, one tmux pane = one split, both ways: DuskTerm split/close/focus/resize/rename send the matching command; tmux notifications update tabs, splits, titles and focus. Closing the tab detaches (`detach-client`), never kills the session. Reconnect (Task 3b paths) re-attaches with `-CC attach -t <session>`.

- [x] **Step 1: Write the failing tests** `parses_begin_end_blocks` (a reply block → one `Begin`, the reply lines, one `End` with the same number); `output_unescapes_octal` (`%output %3 a\\033[1mb\\134` → bytes `a\x1b[1mb\\`); `window_and_layout_notifications_parse`; `layout_string_becomes_tree` (`"b25d,80x24,0,0{40x24,0,0,1,39x24,41,0,2}"` → vertical split of panes 1 and 2 with their sizes; a wrong checksum → `Err`); `commands_encode` (`SendKeys` → `send-keys -t %1 -H 61 0d\n`; `Resize` → `refresh-client -C 120x40\n`); `parser_never_panics` (fuzz-style: 10 000 random byte strings, random splits of valid streams and truncated lines → no panic; property: feeding a valid stream in any chunking gives the same notifications).
- [x] **Step 2: Run** `cargo test -p dt-mod-tmux`. Expected: FAIL.
- [x] **Step 3: Implement** the parser, encoder, layout parser and the bridge: attach with `tmux -CC attach -t <name>` (or `new -s`) on a local PTY or through `SshConfig.command`; build tabs and splits from `list-windows` and `%layout-change`; keep sizes in sync with `refresh-client -C` on window resize; `%exit` closes the control tabs with a notice. No thread beyond the existing transport reader.
- [x] **Step 4: Run** the tests. Expected: PASS. `tmux_ui.sh` control steps: attach in control mode to a session with two windows and a split → two tabs, one with two panes; split in DuskTerm → `tmux list-panes` shows three panes; `tmux new-window` from a shell → a new tab appears; close the tab → the session still exists (`tmux ls`); reconnect re-attaches; same over SSH.
- [x] **Step 5: Commit** `feat(tmux): control mode with windows as tabs and panes as splits` after `verify: ok`.

### Task 20: Containers and virtual machines (all five runtimes confirmed, owner 2026-11-26)

Docker, Podman, Incus/LXC, libvirt and Proxmox are all confirmed; no other change.

**Files:**
- Modify: `crates/modules/docker/src/lib.rs` (new `runtimes.rs`), `apps/duskterm/src/extras.rs` (replace the docker-only path), profile selector provider
- Test: `crates/modules/docker/tests/runtimes.rs`, `spikes/baseline/docker_ui.sh`

**Interfaces:**
- Consumes: `SshConfig.command`, `PaneOptions.remote_command`, `shell_command` (Task 19); existing `parse_ps`, `exec_args`.
- Produces: `pub enum Runtime { Docker, Podman, Incus, Lxc, Virsh, ProxmoxCt, ProxmoxVm }`; `pub fn binary(runtime: Runtime) -> &'static str`; `pub fn list_args(runtime: Runtime) -> Vec<String>` (`docker|podman ps --format …`, `incus|lxc list --format csv -c ns`, `virsh list --name`, `pct list`, `qm list`); `pub struct Guest { pub runtime: Runtime, pub id: String, pub name: String, pub detail: String }`; `pub fn parse_list(runtime: Runtime, output: &str) -> Vec<Guest>` (only running guests); `pub fn open_args(guest: &Guest) -> Vec<String>` (`exec -it <id> sh -c …` as today; `incus|lxc exec <name> -- sh`; `virsh console <name>`; `pct enter <id>`; `qm terminal <id>`).
- Module id stays `docker` (config compatibility), display name "Containers"; palette "Containers: Open" lists every runtime found on `PATH` locally, and on the focused SSH tab's host (detected with `command -v` in one exec).

- [x] **Step 1: Write the failing tests** one per runtime: `podman_ps_parses`, `incus_csv_parses` (only `RUNNING`), `virsh_names_parse`, `pct_list_parses` (header skipped, only `running`), `qm_list_parses`; `open_args_per_runtime` (exact vectors); the existing `ps_output_becomes_containers` stays green.
- [x] **Step 2: Run** `cargo test -p dt-mod-docker`. Expected: FAIL.
- [x] **Step 3: Implement** the module and the app wiring: lists run off the UI thread; a runtime whose command fails (no permission, daemon down) shows its error line in the list, not a crash. PARITY row `docker` loses "not in the profile selector".
- [x] **Step 4: Run** the tests. Expected: PASS. `docker_ui.sh`: a Podman and a Docker container in the smoke image (or the host socket, as today), open each, assert a prompt; over SSH to the test server with a fake `pct` script on `PATH`, assert the command line it received.
- [x] **Step 5: Commit** `feat(containers): Podman, Incus, LXC, libvirt and Proxmox shells` after `verify: ok`.

### Task 21: AI harnesses: detect, install, launch, connect (owner, 2026-11-26)

Harnesses: Claude Code, Codex, OpenCode, Gemini CLI, pi coding agent (pi-mono), DeepSeek harness (`https://github.com/deepseek-ai/deepseek-harness`, its TUI). Aider is dropped. **No guessing:** at implementation time the implementer reads each tool's official docs or repository and records, in `docs/harnesses.md` with the source link and date, its real binary name, version flag, official install and update commands per OS (npm, curl script, winget, pip, as documented), MCP hook and config hooks. Anything not found is marked `unknown` in the table and the matching feature shows "not available" for that harness.

**Files:**
- Create: `crates/modules/harness/` (`dt-mod-harness`: `lib.rs`, `catalog.rs` holding the verified table), `docs/harnesses.md`
- Modify: feature `harness`, `apps/duskterm/src/modules.rs`, profile selector and palette providers, the harness settings page, `module_isolation.rs`, `docs/mcp-server.md` (per-harness commands)
- Test: `crates/modules/harness/tests/`, `spikes/baseline/harness_ui.sh`

**Interfaces:**
- Consumes: the `mcp-server` module's bridge command `duskterm mcp`.
- Produces: `pub enum Harness { ClaudeCode, Codex, OpenCode, Gemini, Pi, DeepSeek }`; `pub struct Entry { pub harness: Harness, pub binary: &'static str, pub version_args: &'static [&'static str], pub install: &'static [InstallCmd], pub update: &'static [InstallCmd], pub mcp: Connect, pub source_url: &'static str }`; `pub struct InstallCmd { pub os: OsFamily, pub argv: &'static [&'static str] }`; `pub fn catalog() -> &'static [Entry]`.
- Produces: `pub fn detect(path_var: &OsStr, pathext: Option<&OsStr>) -> Vec<(Harness, PathBuf)>` (no process spawned; Windows `PATHEXT`); `pub fn parse_version(h: Harness, output: &str) -> Option<String>`; `pub enum Connect { Command(Vec<String>), Snippet { file_hint: String, text: String }, Unsupported }`; `pub fn connect(h: Harness, duskterm: &Path) -> Connect`.
- Expected shapes, to confirm against the docs (tests pin the confirmed values): `claude mcp add duskterm -- <duskterm> mcp`, `codex mcp add duskterm -- <duskterm> mcp`, `gemini mcp add duskterm <duskterm> mcp`, OpenCode as a config `Snippet`; pi and DeepSeek `unknown` until verified.
- UI: per harness "Install" or "Update" runs the official command in a new visible tab only after a confirmation card showing the exact command; never silent, never with elevated rights added by DuskTerm. Launch profiles "Claude Code", "Codex", … run the binary in the focused pane's working directory. "Connect to DuskTerm" shows the command or snippet with "Copy" and "Run in a new tab" (after confirmation); snippets are copied, never written to the harness's files. Versions are read (`<binary> <version_args>`) only when the harness page or selector opens, off the UI thread.

- [x] **Step 1: Write the failing tests** `detects_on_path` (temp dir with executable `claude` and `codex` → both found, nothing else; `claude.cmd` found with `PATHEXT=.CMD`); `versions_parse` (one recorded `--version` output per verified harness → the version); `catalog_has_no_guesses` (every entry has a non-empty `source_url`; entries whose install or MCP is `unknown` produce "not available", not a command); `connect_commands_are_exact` (each verified harness's exact vector or snippet); `module_isolation` gains `harness`.
- [x] **Step 2: Run** `cargo test -p dt-mod-harness`. Expected: FAIL.
- [x] **Step 3: Implement** the catalog from the verified docs, detection, versions, install/update cards, launch profiles and the connect card (it warns when `mcp-server` is off and offers to turn it on).
- [x] **Step 4: Run** the tests. Expected: PASS. `harness_ui.sh`: fake `claude` and `npm` scripts on `PATH` that record their arguments; "Install" shows the card, nothing runs before confirming, then the tab runs the recorded official command; launch the profile and assert cwd; "Connect to DuskTerm", confirm, assert the recorded `mcp add` arguments. Windows check.
- [x] **Step 5: Commit** `feat(harness): detect, install, launch and connect AI harnesses` after `verify: ok`.

### Task 21b: Harness stats, notifications and acceleration (owner, 2026-11-26)

**Files:**
- Create: `crates/modules/harness/src/events.rs` (event decoding), `crates/modules/harness/src/accel.rs` (priority, limits, cache env), `apps/duskterm/src/harness_panel.rs`
- Modify: `crates/dt-term` (OSC 9 and OSC 777 `notify` sequences to a notification event, if not already parsed), `apps/duskterm/src/pane.rs` (notices and system notifications from those events), `crates/modules/stats` and `apps/duskterm/src/stats_bar.rs` (new metrics), the `duskterm` CLI (`duskterm harness-event`), `docs/harnesses.md` (hooks and acceleration per harness)
- Test: `crates/modules/harness/tests/events.rs`, `crates/modules/harness/tests/accel.rs`, `crates/dt-term` tests, `spikes/baseline/harness_ui.sh`

**Interfaces:**
- Consumes: Task 21's `catalog()`; Task 18b's `Metric`, `value`, item config; `dt_core::activity::Notification`; the mcp-server bridge socket.
- Produces (e, stats and notifications): `pub enum HarnessEvent { Usage { input_tokens: Option<u64>, output_tokens: Option<u64>, cost_usd: Option<f64>, model: Option<String> }, SessionStart, SessionEnd, Notify { title: String, body: String }, NeedsInput(String) }`; `pub fn decode(h: Harness, json: &str) -> Result<Vec<HarnessEvent>, HarnessError>` for each officially documented source (Claude Code hooks and statusline JSON, Codex `notify`, OpenCode plugin events; others `unknown`); `duskterm harness-event --harness <id> --pane $DUSKTERM_PANE` reads JSON on stdin and forwards it to the running app over the mcp-server bridge (the pane id is exported to child shells as `DUSKTERM_PANE`). Hook setup is shown as a snippet or command with Copy / Run after confirmation; harness config is never edited silently. OSC 9 / 777 from any harness become DuskTerm notices, and system notifications when the window is unfocused (existing `Notification` path).
- Produces (stats items): `Metric::{HarnessTokens, HarnessCost, HarnessSessionTime, ProcessCpu, ProcessRam, ProcessNet}`; process metrics cover the harness process tree of the focused pane (Linux `/proc/<pid>/stat`, `/proc/<pid>/status`; Windows `GetProcessTimes`, `GetProcessMemoryInfo`); per-process network has no unprivileged source on Linux or Windows: it shows "not available" unless the implementer finds a documented unprivileged one. Harness metrics without data show "not available". A harness panel lists the session's usage events and notifications.
- Produces (f, acceleration, opt-in per profile): `pub struct Accel { pub cpu_priority: Priority, pub io_priority: bool, pub memory_limit_mib: Option<u32>, pub cache_env: bool }` with `pub enum Priority { Normal, AboveNormal, High }`; `pub fn launch_plan(accel: &Accel, os: OsFamily, cache_root: &Path) -> LaunchPlan`; `pub struct LaunchPlan { pub wrapper: Vec<String>, pub env: Vec<(String, String)>, pub notes: Vec<String> }`. Linux: `nice`/`ionice -c2 -n0` and a memory cap through `systemd-run --user --scope -p MemoryMax=` when available; raising CPU priority above normal needs `CAP_SYS_NICE`, so a refusal is shown as a note, never escalated (no sudo). Windows: priority class through `SetPriorityClass` (`ABOVE_NORMAL`, `HIGH`) and a Job Object memory limit. Cache env: `NODE_COMPILE_CACHE`, `npm_config_cache`, `PIP_CACHE_DIR` under `<cache dir>/harness/`, and `TMPDIR`/`TEMP` on a RAM-backed directory (`$XDG_RUNTIME_DIR` on Linux) when present. Each setting is shown on the profile and confirmed before the first launch; `docs/harnesses.md` documents them.
- DuskTerm's own fast, light rendering is the remaining part of "acceleration" and is measured in Task 22.

- [x] **Step 1: Write the failing tests** `claude_hook_json_decodes` (recorded hook and statusline payloads from the official docs → `Usage` and `Notify`); `codex_notify_decodes`; `unknown_harness_source_is_unavailable`; `osc9_and_osc777_become_notifications` (dt-term: `\x1b]9;done\x07` and `\x1b]777;notify;Title;Body\x1b\\` → events with those texts); `launch_plan_linux` (`High` + io + 2048 MiB → wrapper starts with `systemd-run --user --scope -p MemoryMax=2048M` then `nice -n -5` and `ionice -c2 -n0`, plus the cache env vars); `launch_plan_windows` (priority and job limit as notes for the spawn code, same env); `accel_off_is_plain` (default `Accel` → empty wrapper and env); `process_metrics_from_proc_fixture`; `module_isolation` still green.
- [x] **Step 2: Run** `cargo test -p dt-mod-harness` and the dt-term test. Expected: FAIL.
- [x] **Step 3: Implement** decoding, the CLI forwarder, OSC notifications, the panel, the new metrics as Task 18b items, and the launch plan applied at spawn (Windows through the existing PTY spawn: `SetPriorityClass` and an assigned Job Object). Disabled module: no thread, no allocation, no UI, no env changes.
- [x] **Step 4: Run** the tests. Expected: PASS. `harness_ui.sh`: a fake harness that prints OSC 777 and calls `duskterm harness-event` with a recorded Claude hook payload → a notice and the tokens item in the stats bar; launch with acceleration on → `ps -o ni,cmd` shows the nice value or the recorded refusal note, and the env holds `NODE_COMPILE_CACHE`. Windows check.
- [x] **Step 5: Commit** `feat(harness): usage, notifications and launch acceleration` after `verify: ok`. Update `docs/BACKLOG.md`: the four plugins move to done.

### Task 21c: zsh prompt rendering against Tabby (owner, 2026-11-26)

Owner screenshots `Rendering_zsh_Tabby.png` / `Rendering_zsh_DuskTerm.png`: powerline separators, the status check mark, right prompt position, tab title "~". Flow `spikes/baseline/prompt_render_ui.sh`; screenshots in `.superpowers/sdd/2026-11-26-pre-benchmark-realism/render-fix/`.

- [x] **Step 1: Investigate** each defect's root cause with evidence (font and glyph per code point, colors, PTY size timeline, tab title layout).
- [x] **Step 2: Write the failing tests** for each confirmed defect and keep the RED output.
- [x] **Step 3: Implement** the fixes; the tests pass.
- [x] **Step 4: Headless** before/after screenshots of a prompt with the same glyphs.
- [x] **Step 5: Commit** each fix separately (`fix(render): …`) after `verify: ok`.

## Closing

### Task 22: Phase optimization round

**Files:**
- Create: `docs/benchmarks/optimization-2026-11-26.md`
- Modify: `docs/PARITY.md`, `docs/AUTONOMOUS-DECISIONS.md`

- [x] **Step 1: Measure** on a release build in headless `mutter`/Xvfb (not the owner's desktop), with load noted: idle anonymous memory and `Private_Clean` (default build, then every new module on one by one), per-tab memory over 20 tabs, cold start to first prompt, binary size, idle CPU over 60 s with the stats bar visible and hidden, `cargo deny check`.
- [x] **Step 2: Compare** to the budgets (≤ 35 MB anonymous, ≤ 6 MB per tab, ≤ 150 ms, ≤ 60 MB, ~0% CPU, disabled module ~0). Look with hotpath for any bottleneck with a large gain; fix the cheap ones in their own commits after `verify: ok`.
- [x] **Step 3: Write** the report with every number and the machine load; update PARITY rows and the decisions ledger; commit `docs: optimization round for the pre-benchmark work`.

### Task 23: Rebuild the Windows kits

- [x] **Step 1: Build** the gnu kit: `cargo xtask win-kit --build gnu`. Expected: `dist/duskterm-bench-kit-windows.zip` from the current commit, with the updater state field in its schema.
- [x] **Step 2:** The controller (not the implementer) builds the msvc-xwin kit with the command in `bench/windows/README.md` and packages it with `--variant msvc-xwin`.
- [x] **Step 3: Check** both zips: sizes, commit id, `win-kit check` on a dry-run result file; record them in the owner's report (Italian). No commit of `dist/`.
