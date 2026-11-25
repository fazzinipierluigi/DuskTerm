# Connections UI Plan

**Status:** Closed on 2026-11-25. Every step is done; gaps are listed in docs/AUTONOMOUS-DECISIONS.md.

**Goal:** Wire the tested connection cores into the app as Tabby has them: the SFTP panel of SSH tabs with transfers, Telnet and serial profiles, ZMODEM, and the AI chat with real providers. Close with an optimization round.

**Architecture:** SFTP opens a channel on the tab's existing SSH connection, as Tabby does, so no second login is needed. The panel is an overlay over the bottom 80% of the SSH tab. Transfers report progress to a tab-bar button that appears only while transfers run. Telnet and serial become pane backends like SSH. AI providers use one small HTTP/TLS client (`ureq` with `rustls` on `ring`, approved by the owner).

**Spec:** owner decisions of 2026-11-24 in `docs/AUTONOMOUS-DECISIONS.md` and `docs/BACKLOG.md`. Tabby behavior: `tabby-ssh/src/components/sftpPanel.component.*`, `sftpContextMenu.ts`, `session/sftp.ts`, `tabby-terminal/src/middleware/oscProcessing.ts`.

## Global Constraints

- Same rules as before: no secrets in config or logs, every new module disabled costs nothing, binary ≤ 35 MB.
- Every task ends with UI or SSH flows driven by real keys in the test container.

## Tasks

### Task 1: SFTP on the existing SSH connection

- [x] Open an SFTP channel on a connected `SshSession`.
- [x] Entries gain modification time, mode and symlink flag. Add create directory, delete (file and directory) and recursive download and upload.
- [x] Transfers report progress and can be cancelled.

### Task 2: SFTP panel

- [x] "SFTP" button on SSH tabs and the `open-sftp` hotkey.
- [x] Overlay over the bottom 80% of the tab: breadcrumb with editable path, Refresh, Filter, Create directory, Upload files, Upload folder, close.
- [x] Rows: icon, name, size, date, mode. Directories first. Click opens a directory or downloads a file. "Go up" row.
- [x] Context menu: Create directory, Download directory, Download, Delete with confirmation.
- [x] Opens at the shell's directory when reported (OSC 1337 `CurrentDir`, OSC 7).

### Task 2b: SFTP additions requested by the owner (2026-11-24)

- [x] Tabler icons (MIT) across the chrome and the SFTP panel, with the license notice.
- [x] Elevate to superuser: reopen the panel with `sudo` running the server's `sftp-server`, asking for the password (vault or keychain first, as the login password). Refuse clearly when the server has no `sudo` or no `sftp-server`.
- [x] Edit a file: download it to a private temporary file, open it in the user's editor, and upload each save back, replacing the remote file only through a temporary name and a rename. Clean up the temporary file when the panel closes.

### Task 3: Transfers button

- [x] Tab-bar button shown while transfers run, with progress and cancel.

### Task 4: Telnet profiles

- [x] Open, restore and reconnect Telnet profiles. Login scripts run on Telnet too.

### Task 5: Serial profiles

- [x] Open serial profiles with their settings. Login scripts run on serial too.

### Task 2c: Profiles UI requested by the owner (2026-11-24)

The owner could not open or configure an SSH connection from the UI.

- [x] Profiles button in the tab bar that opens the profile selector, as Tabby.
- [x] Settings, Profiles & connections: New profile, edit, duplicate, delete, run.
- [x] Profile editor: name, group, type (local, SSH, Telnet, serial) and the fields of each type, with validation; saved to the config file.
- [x] Real-key flow: create an SSH profile from settings and connect to the test server.

### Task 2d: Terminal line height and glyphs, reported by the owner (2026-11-24)

- [x] Compare cell height, baseline and glyph rendering with Tabby (zsh prompt looks taller, some characters differ) and fix the causes.

### Task 6: ZMODEM

- [x] Protocol core: binary framing, Receiver and Sender, tested against lrzsz both ways.
- [x] Terminal integration: detect sz/rz in pane output, route bytes to the transfer instead of the parser.
- [x] UI as Tabby: save to Downloads / pick files to send, progress line, cancel with Ctrl+C.
- [x] Real-key flow with lrzsz in a local pane (SSH uses the same tee; no remote sz in the SSH test server).

### Task 7: AI chat

- [x] HTTP/TLS client (`dt-http`, done 2026-11-25) and the first providers: Anthropic Messages, OpenAI Chat Completions (also Ollama, LM Studio, OpenRouter, vLLM through a base URL) and Gemini, with streaming and tool calling, tested against a local fake server only.
- [x] Chat panel wired to the existing agent, policy, redaction and audit.
- [x] Agent protocol: tool calls and results carry the provider's ids; tool definitions as JSON schema shared by every provider.
- [x] AI settings page (DuskTerm extra, shown when the module is on): provider, base URL, model, API key into the vault or keychain, approval mode.
- [x] Approval dialog: exact editable command, pane, host highlighted when remote, the model's reason; Run and Deny.
- [x] Real-key flow against the fake provider: explain error, propose fix, approve, run, verify on a local pane.

### Task 8: Verification and optimization round

- [x] fmt, clippy, tests, deny, flows, benchmarks, binary size, docs.
