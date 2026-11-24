# Full Tabby Import Plan

**Goal:** Import what the first import skipped, as the owner asked on 2026-11-24: SSH passwords saved in the system keychain, environment variables of local profiles, and SSH login scripts, which DuskTerm then runs as Tabby does.

**Architecture:** The import reads Tabby's keytar entries through `oo7` (already shipped by GPUI) and stores them where DuskTerm keeps passwords: the vault when it exists or `--vault` is given, else the keychain under DuskTerm's entry. Environment values go to the profile as in Tabby, except values whose names look secret, which go to the vault and are resolved when the profile opens. Login scripts become `[[profiles.ssh.login_scripts]]` and run on SSH output through the same tee as auto sudo.

**Spec:** owner decisions of 2026-11-24 in `docs/AUTONOMOUS-DECISIONS.md`. Tabby behavior: `tabby-ssh` scripts (`expect`, `send`, `isRegex`, `optional`), keytar service `ssh@host[:port]`, account user.

## Global Constraints

- Tabby's files and keychain entries are only read, never changed.
- No secret reaches config files or logs unless Tabby itself kept it in its config (login script `send` text).
- Linux only for keychain reading in this plan. macOS and Windows keychains are recorded as a gap.

## Tasks

### Task 1: Passwords from Tabby's keychain

- [ ] Tests: keytar lookup names (`ssh@host`, `ssh@host:port`), DuskTerm target name, never overwrite an existing DuskTerm password.
- [ ] Read Tabby keytar entries for every imported SSH profile and copy them to the vault or the keychain.
- [ ] The import report counts copied, kept and missing passwords.

### Task 2: Environment variables

- [ ] Tests: plain values go to `env`, secret-looking names go to the vault as `env/<profile>/<NAME>`, report lists both.
- [ ] Resolve vault environment references when the profile opens, unlocking the vault if needed.

### Task 3: Login scripts

- [ ] Tests: import of `expect`, `send`, `isRegex`, `optional`, and the runner: in order, plain or regex match, optional steps skipped when a later one matches.
- [ ] Run scripts on SSH output after login and send the text with a carriage return.

### Task 4: Verification

- [ ] SSH flow with a login script against the test server; import fixtures with keychain entries in the test container.
- [ ] fmt, clippy, tests, deny, UI and SSH flows, binary size. Update docs and commit.
