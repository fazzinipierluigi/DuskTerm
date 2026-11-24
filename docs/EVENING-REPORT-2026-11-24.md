# Evening report, 2026-11-24

Work done autonomously in the afternoon, after the owner's review. Everything is on local `develop`. Nothing was pushed or published.

## Done

| Area | What works | Commits |
|---|---|---|
| Optimization round | Binary 34.19 → 32.99 MB (import keychain through GPUI), crypto deps updated, approved formats pinned by fixtures, idle memory analysed | `d4afc52`, `fa90a1d`, `2910909`, `3e4f939` |
| SFTP panel, as Tabby | Opens from the SFTP button on SSH tabs or `Open SFTP panel`, on the tab's connection, at the shell directory. Breadcrumb, Refresh, Filter, Create directory, Upload files and folder, Go up, rows with size, date and mode, context menu, delete with confirmation | `0b34035`, `470b68f`, `ca275e9`, `890fa5b` |
| Transfers | Tab-bar button with progress while transfers run; choosing a running transfer cancels it | `890fa5b` |
| Tabler icons | Window controls, toolbar, SFTP panel, transfers (MIT, in `NOTICE.md`) | `17fd383` |
| SFTP as root | `Sudo` button and `SFTP: Elevate to superuser`. Tries the saved login password, then asks. SFTP starts only after sudo confirms, so a password never reaches the protocol | `f14ddd1`, `9e94931` |
| Edit remote files | `Edit` in the context menu and `SFTP: Edit file`. Private copy (0700), opens in `$VISUAL`/`$EDITOR` in a new tab or the desktop app, each save uploaded with a safe replace | `e1de61b` |
| Telnet profiles | Open, login scripts, reconnect on a key, restore | `758ed7c` |
| Serial profiles | Open with port and baud, login scripts, reconnect, restore | `879a788` |

Real-key flows in the test container: 51 UI, 53 SSH and SFTP, 7 Telnet and serial.

## Issues found and fixed on the way

- `/tmp` filled up twice. Some edit scripts then failed without showing an error, and commit `66ecbb4` claimed an SFTP test server whose edits never applied. Fixed in `890fa5b`. Builds and tests now keep temporary files in `target/tmp`.
- Docker stopped starting containers twice (many `mongo` containers stuck in "Created"). The flows were rerun once it recovered.

## Not done yet

- ZMODEM in the terminal: only the framing exists; the transfer state machine and the UI are missing.
- AI chat with real providers: needs the HTTP/TLS client and provider accounts, which only the owner can validate.
- Serial newline and output modes keep their defaults; no settings page for them yet.
- SFTP dates are shown in UTC.
- macOS and Windows: the keychain reading of Tabby entries is not compiled or tested there.

## Decisions to review

All recorded in `docs/AUTONOMOUS-DECISIONS.md`. The main ones:

- SFTP panel keyboard use and palette commands go beyond Tabby, for keyboard users and testing.
- The SFTP context menu and confirmations use DuskTerm's palette overlay instead of a native menu, with Cancel first.
- Environment values with secret-looking names and login script answers to password prompts go to the vault or keychain, not to the config file as in Tabby.
