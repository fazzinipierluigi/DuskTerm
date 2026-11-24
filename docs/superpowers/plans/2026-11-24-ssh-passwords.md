# SSH Saved Passwords and Auto Sudo Password Plan

**Status:** Closed on 2026-11-25. Every step is done.

**Goal:** Remember SSH passwords in the system keychain as Tabby does, and offer them at sudo prompts in SSH tabs, as Tabby's `tabby-auto-sudo-password`.

**Architecture:** A GPUI patch gives keychain items a DuskTerm label. `apps/duskterm/src/ssh.rs` loads a saved password before prompting, saves it after a successful login when "Remember" is on, and deletes it when the server rejects it. A new `auto-sudo-password` module crate holds the prompt matcher. SSH panes tee their output through it and offer the saved password on Enter.

**Spec:** owner decisions of 2026-11-24 in `docs/AUTONOMOUS-DECISIONS.md`. Tabby behavior: `tabby-ssh/src/services/passwordStorage.service.ts`, `tabby-auto-sudo-password/src/*`.

## Global Constraints

- Passwords never reach config files, logs, `Debug` output or the session file.
- The vault takes precedence once it is wired. Until then the keychain is the store.
- The sudo password is sent only after the user presses Enter, and only in SSH tabs.
- A disabled module costs nothing: no matcher, no tee.

## Tasks

### Task 1: Sudo prompt matcher

- [x] Port Tabby's matcher tests (every byte split, one-byte fragments, current line only, 4096 limit, reset).
- [x] Implement `SudoPromptMatcher::{push, reset}` with the 20 patterns.
- [x] Commit `feat(modules): add sudo prompt matcher`.

### Task 2: Keychain passwords for SSH

- [x] Patch the GPUI keychain label and record it in `DUSKTERM-PATCHES.md`.
- [x] Add "Remember" to the password prompt.
- [x] Use a saved password without prompting. Delete it on authentication failure and prompt again.
- [x] Save after a successful login when "Remember" is on.
- [x] UI flows with a keychain in the test container.
- [x] Commit `feat(ssh): remember passwords in the system keychain`.

### Task 3: Auto sudo password in SSH tabs

- [x] Tee SSH output through the matcher and offer the saved password with Tabby's hint.
- [x] Enter sends the password and a line feed. Any other key erases the hint and passes through.
- [x] Module toggle, enabled by default.
- [x] UI flows against the test server.
- [x] Commit `feat(modules): add auto sudo password`.

### Task 4: Verification

- [x] fmt, clippy, tests, deny, UI and SSH flows, binary size.
- [x] Update docs and commit.
