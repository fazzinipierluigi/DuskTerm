# Autonomous decisions

Choices made without the owner during overnight work, for review. Newest phases are appended.

Format: decision, reason, alternative, cost to reverse.

## Boundaries kept

- No GitHub repository, remote, push, tag, release or site deployment.
- No use of the owner's credentials, real Tabby configuration, vault, Gist or AI keys.
- No system package changes. Tools stay in `.tools/` or containers.
- No code copied from kitty or iTerm2.

## Performance pass (Phase 1)

| Decision | Reason | Alternative | Cost to reverse |
|---|---|---|---|
| Vendor GPUI 0.2.2 in `vendor/gpui` with four documented patches | Startup, idle wakeups, font memory and ligatures could not be fixed through its public API | Wait for upstream | Medium: patches must be reapplied on upgrade |
| Load only Vulkan drivers matching the installed GPU, unless the user set `VK_DRIVER_FILES` | Unused drivers cost about 130 ms at startup | Accept the slower start | Low |
| Use `unsafe` once, inside vendored GPUI, to set that variable before threads start | The loader reads only the environment. DuskTerm crates keep `forbid(unsafe_code)` | Re-exec the process | Low |
| Shape grid text with `swash` and paint glyphs directly | GPUI's shaping breaks `->` and `!=` | Accept missing ligatures | Low |

## Phase 2: Shell UI

| Decision | Reason | Alternative | Cost to reverse |
|---|---|---|---|
| Config in `config.toml` (syncable), `local.toml` (device) and `session.toml` (restore), schema version 1 | Readable, versioned, and keeps device state out of sync | One file | **Medium: on-disk format, needs a migration once released** |
| Invalid or newer config is never overwritten, and saving is blocked until it is fixed | Protects the user's text | Back up and replace | Low |
| Add the `notify` crate for config hot reload | Reacts to edits with no polling, so idle CPU stays at 0% | Reload on window focus, with no extra thread | Low |
| Allow BSL-1.0 for `xxhash-rust` only, a dependency of `notify` | Permissive and compatible with MIT. The exception covers one crate | Replace `notify` | Low |
| Reuse Tabby's action ids and Linux default hotkeys, leaving shell-editing keys such as `Ctrl-Left` unbound | Same muscle memory, while the shell keeps its own editing keys | Bind them as Tabby does | Low |
| **Reversed on 2026-11-25:** the line editing keys are bound as in Tabby (Ctrl-Left/Right, Ctrl-Backspace, Ctrl-Shift-Backspace, Ctrl-Delete, Alt-Shift-Enter) and send Tabby's bytes | The owner's Tabby uses them; unbound, Ctrl-Backspace deletes one character in bash instead of a word | Keep them unbound | Low |
| Compile Tabby's 191 community color schemes into the binary | No file I/O at startup | Load files from `assets/` | Low |
| Settings is an overlay, not a tab | Much less UI code | A Tabby-style settings tab | Medium |
| The first-run card names Dusk but shows no image | Decoding the mascot pulled in image decoders: binary 30.28 MB against the 30 MB budget, 27.88 MB without | Raise the budget, or ship a pre-decoded image | Low |
| The first-run card is non-modal, not a welcome tab | It never takes keyboard focus from the shell | A Tabby-style tab | Low |
| "Config file" opens the file in the system editor | A multi-line editor widget is a large separate piece | Build a raw editor in the app. **The spec asks for it, so this is a known gap** | Medium |
| Closing a tab does not ask for confirmation, even with a running process | Not implemented yet. **Known gap** | Warn as other terminals do | Low |
| Only the first running instance restores and saves the session, through a lock file | Two windows would overwrite each other's tabs | One session per window | Medium |
| Add `toml_edit`, already in the dependency tree | Saving from Settings keeps the user's comments and unknown keys | Rewrite the file | Low |
| A child that ignores hangup keeps running after its tab closes, while the terminal memory is freed | Same as `nohup`. One reader thread remains until that process ends. **Known limit** | Force-kill the process | Low |
| `font_family`, `ligatures`, `opacity`, `blur`, `cursor`, `cursor_blink`, `word_separator`, `bell`, `focus_follows_mouse` are parsed but not applied yet | Not wired in Phase 2. **Known gap against the spec for font, ligatures and opacity** | Wire them now | Low |
| Right click "Menu" has no context menu yet | Not implemented yet. **Known gap** | Build the menu | Low |

## Phase 3: Module system

| Decision | Reason | Alternative | Cost to reverse |
|---|---|---|---|
| Modules are static crates behind cargo features, with command titles in the manifest | Listing commands in the palette never activates a module | Register commands at activation | Low |
| Module state lives in `[modules]` and module settings in `[module_settings.<id>]` in `config.toml` | Both sync with the rest of the settings | A separate file | **Medium: on-disk format** |
| `quick-cmds` is the first real module and is on by default | It costs nothing until used | A sample module | Low |
| Quick commands accept one line of plain text. Control characters are rejected and Enter is pressed only with `run = true` | A newline or escape in a snippet could run a command without the user's intent | Multi-line snippets with a confirmation | Low |
| RAM per module is a static estimate | A per-module tracking allocator is not built. **Known gap against the kickoff** | Tracking allocator in debug builds | Medium |
| UI contribution points are limited to commands, pickers and profile entries | The other extension points will be added by the phases that need them | Design them all now | Low |

## Phase 4: Connections

| Decision | Reason | Alternative | Cost to reverse |
|---|---|---|---|
| SSH (`russh` + `tokio`, about 4.5 MB in a sample binary) is a cargo feature that is **off by default** | The default binary is 28.2 MB and the 30 MB budget can only be changed by the owner. **Owner decision needed** | Raise the budget and enable SSH | Low |
| Vault uses Argon2id (64 MiB, 3 passes) and XChaCha20-Poly1305 with an authenticated header | Follows the kickoff, and stays usable on the office PC | AES-256-GCM | **High once released: on-disk format. Not released, owner review needed** |
| Use `russh` 0.65 with the `ring` backend | Version 0.54 has known security advisories. `ring` is already in the dependency tree and avoids the `aws-lc` C build | `aws-lc-rs` | Low |
| Unknown and changed SSH host keys always stop the connection before credentials are sent. A changed key is never replaced automatically | Protects against interception | Trust on first use without asking | Low |
| SSH certificates are pinned by their underlying key. CA trust is not implemented | Keeps one simple trust model. **Known gap** | Support `@cert-authority` | Medium |
| With SSH enabled the binary is 31.73 MB, against 28.2 MB without | Measured. This is why the feature stays off until the owner decides | Trim GPUI or raise the budget to 35 MB | Low |
| SSH passwords are asked at each connection and kept only for that attempt. They are not saved in the vault yet | The vault is not wired to the UI yet. **Known gap** | Unlock prompt and saved credentials | Medium |
| Encrypted private key files are not supported yet | Needs a passphrase prompt. **Known gap** | Add the prompt | Low |
| ~~A restored SSH pane opens a local shell~~ Replaced on 2026-11-24 by the owner: restored SSH tabs reconnect, as Tabby. The server key is still checked first, and a changed key is refused | Owner decision | — | — |
| Use `serial2` (BSD-2-Clause or Apache-2.0) instead of `serialport` | `serialport` is MPL-2.0, and widening the license policy is the owner's call | Allow MPL-2.0 | Low |
| Telnet and serial protocol cores exist but are not yet selectable as profiles | Pending wiring in the connection UI. **Known gap** | Wire them now | Low |
| ZMODEM has framing, CRC, escaping and safe file names, but no complete `rz`/`sz` transfer yet | The transfer state machine is a separate piece of work. **Known gap** | Finish it in Phase 4 | Medium |
| SFTP has a tested client (list, upload, download) but no file browser tab yet. Downloads never overwrite and unsafe remote names are refused | The browser UI is a separate piece of work. **Known gap** | Build the tab now | Medium |
| A vault file with unacceptable key-derivation settings is rejected before any work | A damaged or hostile file cannot exhaust memory | Trust the header | Low |

## Phase 5: Migration and sync

| Decision | Reason | Alternative | Cost to reverse |
|---|---|---|---|
| `--import-tabby` is in the default build, at about 0.43 MB | It only runs when asked, and the owner needs it to migrate | Optional feature | Low |
| Import is a command-line flow with preview by default and `--apply` to write. There is no graphical wizard yet | Fastest safe path to a real migration. **Known gap against the kickoff preview UI** | Build the wizard | Medium |
| Plain passwords and login scripts in Tabby profiles are not imported, and the report says so | They must not reach `config.toml` | Move them to the vault | Low |
| Jump hosts, port forwarding, proxies, agent and X11 forwarding are reported as not imported | DuskTerm SSH does not support them yet. **Known gap** | Store them unused | Low |
| Imported Telnet and serial profiles are stored but hidden until those connections are wired | Prevents opening an empty command | Skip them | Low |
| Sync core uses Argon2id and AES-256-GCM, with three-way merge per section and a snapshot before local changes | Follows the kickoff. A conflict changes neither side | Merge per key | **Medium: remote format, not released** |
| Module settings are never synchronized | They may hold API keys or other secrets | Opt-in per module | Low |
| The GitHub Gist transport is **not implemented**. Sync runs only against a test backend | It needs an HTTP/TLS dependency and a real account, which only the owner can validate. **Owner decision needed** | Add `ureq` or reuse GPUI's HTTP stack | Medium |
| Environment variables of Tabby profiles are not imported. The report lists their names only | They often hold tokens, and `config.toml` is not a secret store | Move them to the vault | Low |
| Existing DuskTerm vault entries are never overwritten by an import | Protects newer secrets | Ask per entry | Low |
| Sync uses an authenticated generation counter and refuses older payloads | Blocks replay from Gist history | Trust the latest revision | Low |

## Phase 6: AI

| Decision | Reason | Alternative | Cost to reverse |
|---|---|---|---|
| The default is `ask_always`. The blocklist cannot be disabled and also checks commands edited in the dialog | Kickoff safety requirement | Let the user override a block | Low |
| The blocklist is a safety net, not a sandbox. Anything it cannot parse is never auto-run | Shell syntax cannot be fully analyzed | Run commands in a sandbox | Medium |
| Terminal output is fenced as untrusted data, and redacted before it reaches a provider | Limits prompt injection from programs and remote hosts. It cannot fully prevent it, so approval remains the real control | No fencing | Low |
| Auto modes run only a closed list of read-only programs with plain arguments (`ls`, `pwd`, `whoami`, `uname`, `df`, `free`, `uptime`, `id`, `date`, `hostname`, `git status`). Everything else asks | The first design was default-allow, and review found critical bypasses | A larger list with per-program rules | Low |
| Terminal content reaches the model only for panes the user shared in the current request | Kickoff: no automatic scrollback sending | Ask at each read | Low |
| A command does not run if its audit entry cannot be written | The audit log must be complete | Warn and continue | Low |
| Real providers (Anthropic, OpenAI, compatible endpoints, Gemini) and the chat panel are **not implemented** | They need an HTTP/TLS dependency and a real key, which only the owner can provide. **Owner decision needed** | Add them with `ureq` | Medium |

## Owner decisions (2026-11-24 review)

| Topic | Decision |
|---|---|
| AI auto-run | Keep default-deny with a closed read-only list. Revisit later, cautiously |
| SSH session restore | Must match Tabby 1:1: restored SSH tabs reconnect, not reopen as local shells |
| Tabby import | Owner asked why passwords, login scripts and environment variables are skipped. Goal: import them through the vault and implement login scripts |
| Binary budget | Raised to 35 MB. Every phase ends with an optimization round |
| HTTP/TLS dependency | Approved. Choice of library is delegated |
| WASM plugins | Keep them in the first release |
| Config files | **Approved on 2026-11-24**: TOML `config.toml`, `local.toml` and `session.toml`, schema version 1. The owner considered JSON and kept TOML. Changes now need a migration |
| Vault and sync formats | **Approved on 2026-11-24**: vault Argon2id + XChaCha20-Poly1305 v1, sync Argon2id + AES-256-GCM v1 with parallelism in the header like the vault. Changes now need a migration |

## Owner decisions (2026-11-25, before the second night)

| Topic | Decision |
|---|---|
| Night order | Finish the Tabby settings plan (Tasks 8 to 11), then AI chat with HTTP/TLS and providers, then the Gist transport, then Phase 7 |
| AI testing | Only a local fake provider server. No real provider calls; the owner tests a real provider |
| Network | Allowed for public reads only (Nerd Fonts release API and one font download). No accounts, no Gist created |
| Localization | The owner uses Tabby in Italian. Add a string catalog with English and Italian and make Language work. Order: after the settings plan, before AI chat |
| Owner's Tabby config | Read locally (never committed). Import gaps to close: `enableWelcomeTab`, `profileDefaults`, `language`, `toggle-window`, `insert-new-line` |

## Owner decisions (2026-11-25 morning review)

| Topic | Decision |
|---|---|
| Binary budget | Raised so the WASM host (wasmtime, +15 MB) fits in the default build. Disk size matters little; RAM is what counts. Set to 60 MB by Claude, the CI gate follows |
| Verify host keys | Interface 1:1 with Tabby: the switch exists |
| Real AI provider | The owner tests it in another instance, with keys generated there |
| Memory metric | Delegated to Claude, choosing what best drives optimization: see the row below |
| Priority | Rest of Phase 7 and the SSH gaps first; the Windows build last, right before the real release |
| Settings | Bug: the last rows of a settings page could not be scrolled to. Fonts: a search in the font dropdown and Tabby's live terminal preview on the Appearance page |

| Decision | Reason | Alternative | Cost to reverse |
|---|---|---|---|
| The idle memory budget counts anonymous memory (`Anonymous` in `smaps_rollup`, which equals `RssAnon` here): heap, stacks, buffers. Code pages mapped from files (`Private_Clean`) are reported next to it, not counted | Anonymous memory is what the app allocates and what grows with use; it repeats within 50 kB between runs (8.7 MiB at idle). Code pages move by several MiB with the page cache state for the same binary and the kernel can drop them under pressure, so they hid real changes | Keep `Private_Clean + Private_Dirty` (noisy); PSS (depends on other processes) | Low: both numbers are already sampled |
| Binary budget: 60 MB (60,000,000 bytes in CI) | Leaves room for wasmtime (about 48 MB) and the rest of Phase 7. The crates built for size stay so, since code pages also cost RAM when touched | 50 MB (2 MB margin after wasmtime) | Low |

## Tabby window chrome (after the 2026-11-24 review)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| DuskTerm always requests client-side decorations and draws Tabby's thin frame: tabs, `+`, drag area, settings gear, minimize, maximize and close | The owner wants Tabby's interface. GNOME Wayland draws no frame at all | Server decorations where offered | Low |
| X11 window managers that do not announce `_GTK_FRAME_EXTENTS` keep their own frame. GPUI decides this | Without that hint the compositor cannot place a client frame correctly | Patch GPUI | Low |
| Side tabs get Tabby's 30 px title bar with the window controls | Same rule as Tabby's `isTitleBarNeeded` on Linux | Controls in the side bar | Low |
| Tab bar colors follow Tabby's formulas: bar = background lightness × 0.5625 on dark themes, × 1.5625 on light ones | Tabby derives `--theme-bg-more-2` this way | Fixed colors | Low |
| **Deviation:** inactive tab text mixes foreground toward the bar by up to 40%, keeping WCAG AA contrast. Tabby uses HSL lightness × 0.5 | With Dusk's bluish white the Tabby formula gives a saturated blue at 2.2:1 contrast | Tabby's formula | Low |
| Window and toolbar buttons get Tabby's `rgba(0,0,0,.125)` hover. The close button is not red | Tabby's toolbar hover. Tabby's window controls show no hover color | Red close hover | Low |
| Icons are drawn for DuskTerm. Tabby's toolbar icons come from Font Awesome, which needs attribution | Avoids a license obligation | Bundle Font Awesome with attribution | Low |
| A window move starts on the first drag motion, not on press | Starting on press lets the window manager take the pointer and breaks double click to maximize | Start on press | Low |
| Settings open as a tab after the terminal tabs, as Tabby. Escape still closes it, which Tabby does not. Not yet like Tabby: the settings page content and controls. There is no activity dot or progress bar on tabs, no tab context menu and no profile icon | Next steps | — | — |

## SSH restore and reconnect (after the 2026-11-24 review)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| A restored SSH tab reopens at once with "Reconnecting to user@host..." and runs the normal key check and login | Tabby restores and reconnects SSH tabs | — | Low |
| Restored and new connections run one at a time through a queue | Each may ask for a key decision or a password, and two prompts at once would mix up answers | Parallel connections with per-tab prompts | Low |
| A closed SSH session shows "Press any key to reconnect" and reconnects in the same tab, keeping its scrollback | Tabby's SSH tab behavior | Enter closes the tab | Low |
| A failed or cancelled connection shows its reason inside the tab, not in a popup | Tabby shows connection errors in the tab | Popup | Low |
| **Differs from Tabby:** the password is asked in a popup, not inside the terminal, and is not remembered | Saved passwords need the vault wiring, which is the next step | In-terminal prompt | Low |
| SSH is in the default build (32.63 MB, budget 35 MB). CI enforces 35 MB | Owner raised the budget so SSH can ship by default | Keep it optional | Low |

## SSH saved passwords and auto sudo password (owner request, 2026-11-24)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| Remembered SSH passwords go to the system keychain through GPUI's credentials API: Secret Service on Linux, Keychain on macOS, Credential Manager on Windows. No new dependency | Owner decision. GPUI already ships `oo7` | `keyring` crate | Low |
| One keychain entry per `ssh://user@host:port`, labeled `DuskTerm` (GPUI patch 5) | Tabby keys by host, port and user. One entry per account avoids picking the wrong user | Tabby's `ssh@host:port` service | Low |
| "Remember" is off by default and toggled with Tab or a click in the password prompt | Tabby's prompt has an unticked "Remember" checkbox | On by default | Low |
| A saved password logs in without a prompt. If the server rejects it, it is deleted and the password is asked again in the same tab | Tabby's behavior | Keep it and ask | Low |
| The vault is not wired yet, so the keychain is the only store. Tabby prefers the vault when enabled | Vault wiring is the next step | — | — |
| Test container runs gnome-keyring on a session bus and needs `--cap-add=IPC_LOCK` | gnome-keyring cannot drop capabilities otherwise | Mock keychain | Low |
| `auto-sudo-password` module, on by default, SSH tabs only: a sudo prompt shows Tabby's hint (with DuskTerm's name), Enter pastes the saved password and a line feed, any other key erases the hint and passes through | Tabby's built-in plugin, not blacklisted by default. Nothing is sent without Enter | Auto-type | Low |
| The sudo user named in the prompt picks the keychain entry for the same host and port. sudo-rs prompts use the login user | Same lookup as Tabby | Login user only | Low |
| The matcher uses `regex-lite` instead of `regex` | Saves 0.65 MB. Tabby's patterns need no Unicode classes. Tests cover every language | `regex` | Low |

## Vault in the app (2026-11-24)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| The vault is set up from Settings > Vault with one passphrase field, as Tabby's "Set master passphrase" | Tabby has no confirmation field | Ask twice | Low |
| Once a vault exists, SSH passwords go to it under `ssh/user@host:port` (the Tabby import's name) instead of the keychain | Tabby prefers the vault when enabled | Keychain only | Low |
| The vault unlocks on first use, not at startup. The prompt offers Tabby's remember times (do not remember, 1, 5, 15 min, 1 hour, 1 day, 7 days), 1 minute by default. Tab cycles them | Tabby's unlock dialog | Unlock at startup | Low |
| **Differs from Tabby:** the remember choice lasts until DuskTerm closes. Tabby keeps it across restarts | Avoids a new device file for one value | Store it in `local.toml` | Low |
| A wrong passphrase shows "Incorrect passphrase" unless the waiting action opened its own prompt. SSH then asks for the password | Tabby shows the error and the action fails | — | Low |
| "Erase the Vault" asks Keep or Delete, with Keep first, and deletes the file | Tabby's dialog. Enter alone never erases | — | Low |
| Each secret row offers Show and Delete. Tabby also has Rename, Replace and Export | DuskTerm stores only SSH passwords for now | — | Low |
| Not done: Tabby's "Encrypt config file" option | Needs a config format change, which the owner must approve | — | — |
| Sudo lookups now go through the workspace, so a locked vault asks for its passphrase at a sudo prompt, as in Tabby | One store for logins and sudo | — | Low |

## Full Tabby import (owner request, 2026-11-24)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| SSH passwords Tabby saved in the system keychain (keytar: service `ssh@host[:port]`, account user) are copied. Verified on Linux; macOS and Windows unverified | Owner asked for a full import. macOS and Windows keychain reading is a gap | — | Low |
| Plain environment values are imported and expanded like Tabby (`$NAME`, `%NAME%` on Windows, unknown names empty) | Tabby's behavior | — | Low |
| **Differs from Tabby:** environment values whose names look secret (TOKEN, SECRET, PASSWORD, PASS, KEY, AUTH, CREDENTIAL...) and login script answers to password-like prompts go to the vault or keychain. The config keeps `secret:...` references, read when the profile opens or connects | The kickoff rule: no secrets in config files. Tabby keeps them in its config | Keep them in config like Tabby | Low |
| Login scripts follow Tabby: checked per output chunk, in order, text sent with a line feed, `\x`/`\u`/C escapes, leading scripts without `expect` sent at connect, optional scripts dropped on a non-matching chunk | Tabby's `LoginScriptProcessor` | — | Low |
| An invalid regular expression in a login script is skipped. Tabby throws | Avoids breaking the connection | — | Low |
| Login scripts run on SSH only for now. Tabby also runs them on Telnet and serial | Those connections are not wired yet | — | — |
| The import reaches the keychain through a headless GPUI app (GPUI patch 6) instead of calling `oo7` | Calling `oo7` from the app compiled a second copy of the D-Bus stack (1.3 MB). Writing now also works on macOS and Windows. Reading Tabby's entries on macOS and Windows was added on owner request and is **not compiled or tested there yet** | Call `oo7` directly | Low |

## SFTP panel (2026-11-24)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| Icons are Tabler Icons (MIT), embedded as SVG | Owner request | Own drawings | Low |
| SFTP runs on the tab's SSH connection, as Tabby, with no second login | Tabby's behavior | Second connection | Low |
| **Beyond Tabby:** arrow keys, Enter and Delete work in the listing, and the panel actions are also palette commands (`SFTP: Upload files`, ...) | Keyboard use, and testable with real keys | Mouse only | Low |
| The context menu and the delete confirmation use the palette overlay, with Cancel first. Tabby uses a native menu and a dialog with Delete as default | One overlay style in DuskTerm. Enter alone never deletes | Native menu | Low |
| Dates are shown in UTC | No time zone dependency yet | Local time | Low |
| `DUSKTERM_TEST_PICK` answers file dialogs in the test container, which has no desktop portal | Test hook only | Portal in the container | Low |

## Second night (2026-11-25)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| Color scheme page follows Tabby: mode switch, Generate 256-color palette, Harmonious palette, Dark mode and Light mode lists, current scheme preview, search, two rows of swatches per scheme | Tabby's `colorSchemeSettingsTab` | — | Low |
| **Differs from Tabby:** the list rows show swatches only, not a full preview each. Only the current scheme has the `ls` preview | About 190 schemes × a 5-line preview is thousands of elements laid out on every settings repaint | Preview on every row | Low |
| **Not done:** Tabby's Edit, Save and Delete of custom schemes (color pickers). Imported custom schemes still apply | Needs a color picker widget; later | — | — |
| The old scheme picker in the command palette is removed; the settings list replaces it | One way to choose a scheme, as Tabby | Keep both | Low |
| "From system" follows GPUI's window appearance and re-applies the scheme when the desktop switches | Tabby's `colorSchemeMode: auto` | — | Low |
| Tabby's own "Tabby Default" and "Tabby Default Light" are built-in schemes, listed after Dusk | The light mode default named them but they were missing, so light mode fell back to Dusk. The owner uses "Tabby Default" | — | Low |
| Generated 256-color palettes are stored once per distinct palette for the life of the process, and `Theme` keeps a reference | `Theme` is `Copy` and passed by value everywhere. 960 more bytes inside it would be copied on every use | `Arc` or a larger `Theme` | Low |
| HTTP/TLS client: `ureq` 3 (blocking, no runtime) in a new `dt-http` crate, with `rustls` + `ring` and the platform verifier | `rustls` and `ring` were already in the tree. The platform verifier uses the OS certificate store, so corporate proxies with their own roots work, which matters for the office PC. No thread or state until a `Client` is created. GPUI's `reqwest` would add `hyper` and `h2` to a binary close to its budget | GPUI's `reqwest`, `webpki-roots` only | Low |
| `cargo-deny`: `CDLA-Permissive-2.0` allowed for `webpki-root-certs` only | Mozilla's root list used by the platform verifier; a permissive data license | — | Low |
| Font picker logic is in a new `dt-fonts` crate (release asset list, zip extraction, font check with `swash`, install directory) with no network or UI | Testable without the network | Inside the app | Low |
| Font picker: one searchable selector with Included, Nerd Fonts and System groups. A Nerd Font downloads only when chosen, with the percentage under the Font row; only `*NerdFontMono-*.ttf` files that parse as fonts are kept, in the data directory (`~/.local/share/duskterm/fonts` on Linux, `%LOCALAPPDATA%` on Windows) | Owner request of 2026-11-24 | — | Low |
| Fonts other than the embedded one are shaped and drawn by GPUI's text system; the embedded font keeps DuskTerm's own shaper | One copy of each downloaded font in memory (GPUI's). The own shaper reads the embedded bytes from the binary; using it for downloaded fonts needs a second copy or a GPUI patch. To measure in the optimization round | Own shaper for every font | Medium |
| System fonts are listed when their name looks monospaced (Mono, Code, Console, Courier, ...) | GPUI reports no monospace flag; measuring every installed font would load them all | Measure each font | Low |
| A downloaded family is loaded into GPUI only when it is the chosen font | Loading every download at startup costs memory and start time | Load all | Low |
| The Nerd Fonts release list is cached for a day; offline, the last cached list is used | Plan | — | Low |
| Tabby's `terminal.font` imports its first CSS family; any JetBrains Mono Nerd Font variant maps to the embedded font. Tabby's Fallback font row now works (GPUI font fallbacks) | The owner's Tabby uses "JetBrainsMono Nerd Font" | — | Low |
| **Not done:** Delete action for a downloaded family in the picker (the `dt-fonts::remove` function exists) | Needs a row action in the selector | — | — |
| Window "Theme" and Appearance "Terminal background" are shown as not supported | DuskTerm has one interface theme derived from the color scheme, so both of Tabby's choices would look the same | Add UI themes | Low |
| Release builds use fat LTO and one codegen unit; a `flow` profile keeps quick builds for local Docker flows | 3.7 MB smaller binary (36.68 → 32.96 MB) for the same code. Longer release builds | Thin LTO | Low |
| Terminal page follows Tabby's order and headings. New working rows: Draw bold text in bright colors, Bracketed paste, Replace line breaks, Trim whitespace (Tabby's defaults: on, on, off, on), Terminal bell, Auto-open a terminal | Tabby | — | Low |
| **Differs from Tabby:** the bell choices are Off, Visual and Notification. Tabby's Audible becomes Notification on import | GPUI plays no sounds; a desktop notification while the window is inactive is the nearest signal | Play a sound file | Low |
| Not supported yet, shown disabled: Frontend, Sixel, Word separators editing (the setting works from the config file), Require a key to click links (links are not clickable yet), Copy with formatting (GPUI's clipboard is plain text), Flash taskbar (GPUI has no X11 urgency call) | Missing platform support or features | — | — |
| SSH page: Warn when closing active connections works (`[ssh] warn_on_close`, Tabby's `ssh.warnOnClose`, off by default). **Verify host keys stays always on** and its row is disabled | Turning verification off would accept unknown or changed server keys silently: a security risk the owner should decide on | Make it a switch like Tabby | Low |
| Removed unused `dt-module-api` dependencies from the telnet and serial modules | `cargo` warned | — | Low |
| Hotkeys page is Tabby's table: search, one row per action, key chips (click to replace, × to remove), Add... to record one more. Keyboard: Enter adds, Delete removes the last chip | Tabby's `multiHotkeyInput` | — | Low |
| Recording happens in the row ("Press the key now") instead of Tabby's modal with a timeout | Fewer overlays; Escape cancels | Tabby's modal | Low |
| **Not done (Task 9):** the `warn_on_close_ssh_asks` real-key flow. The prompt is GPUI's dialog, which the Xvfb container cannot answer reliably | Covered by reading the code path only | — | — |
| Vault page follows Tabby's layout: centered call to action, Options buttons, secrets with a ⋮ menu (Show, Delete), Encrypt config file shown disabled | Tabby. Rename, Replace and Export apply to file secrets only, which DuskTerm does not store | — | Low |
| **Differs from Tabby:** the Options dropdown is two buttons, and the vault filter is missing | Few secrets today | Dropdown and filter | Low |
| Plugins page: Tabby's Available and Installed tabs with search. Installed lists DuskTerm's modules with Enable or Disable; Available says network installs are not supported. Installed opens first | Available has nothing to show yet | Tabby's default tab | Low |
| Config file page: the file's path and text, Open in editor, Show config file, live "Invalid syntax: ..." check, and a read-only Defaults tab | Tabby's page | — | Low |
| **Not done:** editing the config file inside the page with "Save and apply" | Needs a multi-line text editor widget; the external editor and live reload cover it | Build the widget | — |
| Config sync page shows Tabby's rows disabled until the Gist transport exists | Owner order: Gist after AI chat | — | — |
| Localization: catalogs keyed by the English text, as Tabby's. Italian comes from Tabby's own `it-IT.po` (MIT, attributed in NOTICE.md), plus `duskterm-it-IT.po` for DuskTerm-only strings. Tabby's wording wins on conflict. The catalog loads only when the language is not English | The owner uses Tabby in Italian: the same words. No cost in English | Own translations everywhere | Low |
| Language setting: Automatic (system `LC_ALL`/`LC_MESSAGES`/`LANG`, Tabby's default), English, Italiano; imported from Tabby's `language`. It switches without a restart | Tabby | — | Low |
| Translated so far: settings sidebar, page titles, rows, descriptions, headings, choices, the new pages, tab menu, command palette titles, selector placeholders, the Settings tab title. **Still English:** the profile editor, message boxes, the welcome card, SFTP panel and some notices | Settings first; the rest is mechanical work for a later pass | — | — |
| On Windows "Automatic" reads only the same variables, so it usually means English there; the import of Tabby's `language` sets Italian explicitly | Reading the Windows user locale needs a platform call | Win32 locale API | Low |
| Tabby's `profileDefaults` are applied to each imported profile of that type (profile values win). **Not done:** applying them to profiles created later in DuskTerm | Tabby applies them at runtime; DuskTerm has no per-kind defaults store yet | Runtime defaults | Low |
| Tabby's `toggle-window` (a global hotkey) stays unmapped and is listed in the import report | GPUI has no global hotkey API | Platform hotkey code | — |
| Fixed: settings opened with the keyboard row on a heading; the profile tree text was unreadable (no text color); filter boxes reset the row on other pages | Bugs found while testing in Italian | — | — |
| AI providers: Anthropic Messages, OpenAI Chat Completions and Gemini over `dt-http`, all streaming (server-sent events) with tool calls. OpenAI-compatible servers (Ollama, LM Studio, OpenRouter, vLLM) use the OpenAI kind with their base URL; a missing key sends no Authorization header | Kickoff §8.1 | — | Low |
| The agent keeps the provider's tool call ids and pairs each result with its call. When context trimming leaves a result without its call, the result is sent as plain user text | Real APIs reject unpaired tool results | — | Low |
| Tested only against a local fake server, per the owner's choice for this night. **Not tested against a real provider** | Owner decision 2026-11-25 | — | — |
| AI assistant is a module ("AI assistant"), **off by default**, turned on under Plugins. Its commands: AI: Open chat, Explain the last error, Explain the selection, Generate a command | Kickoff: a disabled module costs nothing; the user chooses a provider first | On by default | Low |
| The chat is a 380 px panel at the right of the terminal area, bound to the pane focused when it opened. Escape or × closes it and stops the agent thread | Kickoff: side panel or tab | A tab | Low |
| The agent runs on its own thread; terminal reads, commands and approvals go to the UI thread through channels with timeouts (reads 15 s, approvals 10 min, commands their timeout + 10 s) | GPUI entities live on the UI thread | — | Low |
| Approval is a card in the chat with the exact editable command, the pane and host (red border when remote), the policy reason, hidden characters shown, the model's reason; Enter runs, Escape denies | Kickoff §8.1 | A modal dialog | Low |
| `run_command` waits for the shell integration block (OSC 133) of the typed command. A pane that never reported one gets the marker fallback: the command is followed by `printf` of a unique marker with `$?`, the output is read between them, and the result says the fallback was used. POSIX shells only (not fish, PowerShell or cmd); the marker line is visible in the terminal | Kickoff §8.1 | Hidden marker | Low |
| Only the API key and the process environment feed the redactor; vault secrets are not read for it | The vault may be locked; asking for the passphrase to chat would be surprising | Unlock to read all secrets | Low |
| AI settings page (DuskTerm extra, after Config file): Provider, Base URL (with Ollama, LM Studio, OpenRouter suggestions or any typed URL), Model (Claude 5.5 models suggested for Anthropic, any typed name), API key (vault when set up, else keychain), Approval mode. Stored under `[module_settings.ai]` | No format change: module settings already exist | — | Low |
| A local OpenAI-compatible base URL needs no key; a missing key otherwise shows a notice in the chat | Ollama and LM Studio have no keys | — | Low |
| The audit log is `ai-audit.log` in the data directory | Kickoff: local audit of every tool call | — | Low |
| Gist transport: the sealed sync payload is one base64 file (`duskterm-sync.txt`) in a private Gist, created on the first push; the Gist's newest history version is the revision | The engine already seals one payload; per-section files would leak which sections changed | Kickoff's per-section files | Low |
| GitHub has no conditional Gist update, so a push re-reads the revision right before writing; two devices pushing within that window can still overwrite each other (the engine snapshots before every overwrite) | API limit | — | Low |
| Config sync page (Tabby's rows, Gist in place of Tabby Web): Gist id or URL (empty creates a private Gist), token and passphrase into the vault or keychain, Sync now, Sync automatically (at start and 10 s after a settings change), Sync hotkeys and Sync window settings as exclusions. Sync Vault stays disabled | Kickoff §8.2, owner's order | — | Low |
| A conflict asks once for all sections: keep this device's settings or the synced ones. **Differs from kickoff:** no per-section diff dialog yet | Time | Diff dialog | Low |
| Not done for sync: interval sync with backoff, pause, toolbar button, palette commands, restore from snapshot in the UI (snapshots are written), GitHub device flow login | Time | — | — |
| **The sync UI has no end-to-end flow**: the container has no keychain for the token, and DuskTerm has no test hook that bypasses secrets. The engine and Gist transport are covered by Rust tests with two devices on a fake GitHub | No secret bypass in the product | Add a vault-based flow | — |

## Phase 7 work (2026-11-25)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| Linkifier module (on by default, as in Tabby): URLs, IP addresses, Unix and Windows file paths with Tabby's patterns; OSC 8 hyperlinks first. "Require a key to click links" works (No modifier by default, as Tabby), imported from `clickableLinks.modifier` | Links were not clickable; Tabby built-in | — | Low |
| **Differs from Tabby:** OSC 8 links used to need Ctrl in DuskTerm; they now follow the same setting, so a plain click opens them by default | One rule, as Tabby | Keep Ctrl for OSC 8 | Low |
| Tabby's Windows path pattern uses `+` instead of `{1,1024}`; links are not underlined on hover yet | Rust's `regex` size limit; time | — | Low |
| File links open only if the file exists, relative paths against the pane's working directory | Tabby's `verify` | — | Low |
| search-web module (on): "Search the selection on the web" opens `[module_settings.search-web] url` with `%s`, Google by default | Community plugin `tabby-search-in-browser` | Another default engine | Low |
| save-output module (on): "Save the output to a file" writes the focused pane's scrollback and screen as text to a file the user picks. **Differs from the plugin:** a one-shot save, not continuous logging | Continuous logging needs a tap in the output path | Stream to a file | Low |
| **Needs the owner:** WASM plugin host. ADR 0003 chose wasmtime behind a separate feature; it adds 15.09 MB, which would take the default binary to about 48 MB against the 35 MB budget. Options: a separate plugin-enabled build, a higher budget, or wasmi (2.97 MB, no component model) | Budget changes and big dependencies need the owner | — | — |
| docker module (off by default): "Docker: Open a container" runs `docker ps` off the UI thread, lists running containers in the palette, and opens a tab with `docker exec -it <id>` into bash or sh. **Differs from the plugin:** containers are not listed among profiles in the selector | No blocking `docker ps` when the selector opens | Profile entries refreshed in the background | Low |
| title-control module (off by default): `[module_settings.title-control]` `remove_prefix`, `remove_suffix` (lists) and `max_length` trim tab titles the user did not set by hand. **Not done:** a settings UI for it, and a real-key flow | Community plugin `terminus-title-control` | — | Low |
| highlight module (off by default): `[[module_settings.highlight.rules]]` with `text` (or `regex = true`), `case_sensitive`, `color`, `background`; rules compile once per settings change and recolor visible rows (cursor and selection keep their colors). **Not done:** a settings UI for the rules | Community plugin `tabby-highlight` | — | Low |
| Highlight columns are counted on the row's text; rows with wide characters before a match can be offset by one column per wide character | Simpler mapping; rare in log keywords | Map through cells | Low |
| workspaces module (on): "Workspaces: Save the open tabs" asks a name and writes the tabs, splits, profiles and directories in the session file format under the data directory's `workspaces/`; "Open" adds them next to the open tabs; "Delete" removes one | Community plugin `tabby-workspace-manager`; no new file format | — | Low |
| SSH local port forwarding works: Tabby's `forwardedPorts` are imported into `forwarded_ports` (Local, Remote, Dynamic kept); Local ones open with the session, listening on their address (127.0.0.1 when empty), each connection over a `direct-tcpip` channel. A port that cannot open is reported in the terminal. Tested end to end against the in-process server | Phase 4 gap; Tabby | — | Low |
| Remote forwarded ports are requested with `tcpip-forward` and relayed to their local target | Tabby | — | Low |
| Profile editor Ports page: one row per forwarded port with kind (click cycles Local, Remote, Dynamic), listen address, target (`host:port`; Dynamic shows "SOCKS proxy"), description and remove; Add a port. | Tabby's Ports page | — | Low |
| Keyboard-interactive authentication: when password authentication fails, DuskTerm tries keyboard-interactive and answers hidden prompts that ask for a password with the same password (the usual PAM case). **Not done:** prompts for other answers, such as one-time codes; they end the attempt with "authentication failed" | Tabby shows a panel for every prompt; a cross-thread prompt UI is larger work | Tabby's panel | Low |
| Import from Tabby is in the app: Settings, Application, "Import from Tabby" shows the preview in the palette (Import first, Cancel, then every imported, adapted and skipped line) and applies it with a backup of the config; secrets go to the vault or keychain. The welcome card points there. **Differs from the CLI:** Tabby's own vault and the SSH passwords Tabby kept in the keychain still need `duskterm --import-tabby --apply [--vault]` | The keychain copy needs the CLI's headless keyring session | A full wizard | Low |
| Sync automatically also runs every 5 minutes; after a failure it waits 1, 2, 4... up to 60 minutes. Automatic runs report failures in the log only; "Config sync: Sync now" is a palette command | Kickoff: interval, backoff, palette commands | Tabby's every minute | Low |
| Window Opacity (0.1 to 1.0) and Acrylic background work: the window asks the compositor for a transparent or blurred background, and the terminal, panes, tab bar and settings paint their backgrounds with that alpha. Blur depends on the compositor (KDE yes, GNOME no). Not checked visually: the test container has no compositor that shows transparency | Tabby's Window page | — | Low |
| The tab menu has Tabby's Color with Tabby's seven colors (palette list, current one checked) | Tabby | Color picker | Low |
| The hotkey table records sequences: chords pressed within one second of each other become one hotkey (Ctrl-K Ctrl-S), shown while recording | Tabby's hotkey input | — | Low |
| Word separators work: Tabby's `wordSeparator` drives double-click selection (whitespace always separates), editable from the Terminal page; before tonight the setting was stored but unused | Tabby | — | Low |
| Crates off the terminal's hot path build with `opt-level = "s"` in release (rustls, ureq, zip, serde_json, the HTTP, fonts, AI, sync, import, highlight and linkifier crates): 35.17 MB → 34.82 MB, under the CI gate of 35,000,000 bytes with 176 KB to spare | The default binary had crossed the gate. **Correction:** earlier tonight I compared sizes in MiB; the gate counts decimal bytes | Raise the budget (owner's call) | Low |
| "Verify host keys when connecting" is Tabby's switch (`ssh.verifyHostKeys`, on by default, imported). Off: no trust prompt, any server key is accepted and nothing is written to `known_hosts` | Owner: interface 1:1 with Tabby | Keep always on | Low |
| Accent: mint #95FEA2 on dark schemes (Dusk included, its cursor too) and deep blue #113E5D on light ones, replacing the amber | Owner offered both colors; each keeps 4.5:1 contrast only on one kind of background | One accent everywhere | Low |
| Linux app icon: `packaging/linux` holds the desktop entry and hicolor PNGs made from `docs/assets/icon.png`; `cargo xtask install-desktop` installs them in `~/.local/share` for the `duskterm` app id. The app never writes them itself | GNOME Wayland takes window icons only from a desktop entry matching the app id | The app installing its own entry on start (writes to the home without asking) | Low |
| Start page when no tab is open, as Tabby: Dusk (480 px PNG, 308 KB in the binary, decoded only while shown) in place of the logo, the name, New terminal, Profiles & connections, Settings, and the version | Owner request | — | Low |
| SSH agent login: Tabby's Agent method uses `SSH_AUTH_SOCK`; Auto with no key file tries the agent first and asks for the password in the same tab when the server rejects its keys | Tabby | — | Low |
| Agent forwarding (Tabby's `agentForward`, imported, Advanced page toggle) pipes the server's agent channels to `SSH_AUTH_SOCK`. With it off, those channels are refused; before, russh accepted them by default (nothing was connected behind them) | Tabby; least privilege | — | Low |
| Jump hosts as Tabby's `jumpHost` (imported, General → Connection → Jump host, chains allowed, loops refused). Each hop, from the first to connect, gets its key checked through the hops before it, then its key file, agent, saved password or a typed one; the target's key is then probed through the chain. Hop credentials live only in the pane's connector, for reconnects | Tabby | — | Low |
| X11 forwarding as Tabby's `x11` (imported, Advanced page toggle), done as OpenSSH: the server gets a random fake `MIT-MAGIC-COOKIE-1`; an X client's setup packet must carry it and gets the real cookie from `XAUTHORITY` before reaching `DISPLAY` (unix socket or TCP 6000+n). Other cookies are refused, and X11 channels are refused when the option is off (russh accepted them by default) | Tabby; OpenSSH security model | — | Low |
| SSH flows: jump host and X11 checks live in `ssh_more_ui.sh` with waits that poll the servers' logs. The long `phase4_ssh.sh` with fixed sleeps fails at random when another session loads the machine | Reliable checks | — | Low |
| hotpath profiling (owner request): `hotpath` 0.33 in `duskterm`, `dt-term` and `dt-render`, features `hotpath` and `hotpath-alloc` chained from the app, never default. Instrumented: `main`, `Terminal::feed`/`resize`, `capture`, `paint`, `shape`. Guide in `docs/benchmarks/hotpath.md`. No CI workflow, no hotpath-cloud | Owner asked; the setup guide advises local setup only | — | Low |
| Keyboard-interactive prompts as Tabby: the saved password answers one hidden password prompt, every other server prompt (one-time codes, questions shown as typed) is asked in the palette with the server's own text, one at a time; Escape cancels the login. Tabby's "Interactive" method is enabled and asks every prompt | Tabby | — | Low |
| Quick commands, Highlight and Title control get settings pages at the end of the sidebar, after AI assistant (Tabby plugins add their own tab). List entries are added through a few selector questions and deleted with Enter after a confirmation | Owner: no config-file-only features; keeps the existing pages' keyboard positions | Tabby's alphabetical placement | Low |
| `mcp-server`: MCP clients start `duskterm mcp`, a stdio bridge to the running app over a unix socket in the user's runtime directory (0700/0600), instead of the community plugin's unauthenticated localhost HTTP. Tools are the AI module's, run by its `ToolRunner` (redaction, audit in `mcp-audit.log`, AskAlways). Reading a pane asks once per client; every command asks, Deny first. In the default build, module off | Any local process could drive a localhost HTTP server; the socket limits it to the same user | Streamable HTTP with a token | Medium: clients would need another transport |
| `background`: an image behind the text (`[module_settings.background]` `image`, `opacity`), settings page after Title control. Layers: the scheme color, the image with its opacity, then the terminal with its default fill transparent; cells with their own color stay opaque. Off by default | Tabby's background plugin | — | Low |
| Custom color schemes as Tabby's `terminal.customColorSchemes`: `appearance.custom_color_schemes` in the config, listed first on the Color scheme page, imported and selectable. Each distinct scheme is allocated once (interned) so pages keep `&'static Scheme` | Owner's office scheme "Hacker" | Owned `Scheme` with `String` names (wide refactor) | Low |
| Tabby's `ssh.knownHosts` imported: its base64 SHA-256 `digest` becomes `SHA256:<digest without padding>` in `known_hosts`; a host already known with another key is left alone | 49 trusted hosts in the office config | Ask again on first connect | Low |
| WASM plugin host (ADR 0003): wasmtime 51 with the component model, in the default build (binary budget raised to 60 MB for it). Interface `duskterm:plugin@0.1.0` (`crates/dt-wasm-host/wit/plugin.wit`): palette commands answering with a message or text typed into the active pane, and an output hook. Permissions `terminal-input` and `terminal-output` in `plugin.toml`, shown on the Plugins page; plugins are off until turned on (`[modules] "plugin:<name>" = true`). Each call: 32 MiB memory cap, 500M fuel; a trap stops the plugin, never the app. The engine exists only while a plugin is on. Plugins live in `<data dir>/plugins/<name>/`. The output hook gets each finished command (shell integration) only while a plugin with `terminal-output` is on | ADR 0003, owner decisions of 2026-11-25 | Epoch interruption (needs a timer thread) | Medium: the WIT version is a compatibility promise once published |
| Quake docking on X11 through a second `x11rb` connection: the app window is moved to the primary RandR monitor (Tabby's `dock`, `dockFill`, `dockSpace`, `dockAlwaysOnTop` via `_NET_WM_STATE_ABOVE`), and the toggle-window chord is grabbed on the root window (with Caps Lock and Num Lock variants) by one thread that blocks on X events. **Differs from Tabby:** the hotkey acts only while the window is docked or the user set `toggle-window` in the config (the Hotkeys page or the Tabby import writes it). Otherwise nothing is grabbed, no thread or X connection exists, and Ctrl-Space (Tabby's default chord, still shown on the Hotkeys page) reaches the terminal as NUL for Emacs and readline. Clearing the hotkey removes the thread and the grab. A chord another client holds is logged and skipped. Wayland only minimizes (owner decision). The window is placed again when it first becomes active, since a window manager may apply its own geometry while mapping it. Vendored GPUI patch 9 makes `X11Window::window_handle` return the window id (it was `unimplemented!()` and panicked). With server-side decorations (openbox) the frame, not the client, sits on the edge, so the frame is slightly larger than the docked size | Tabby grabs Ctrl-Space globally from every application; the project rule wants disabled features to cost no threads | Tabby's always-on grab | Low |

## Windows benchmark kit (Task 13, 2026-11-25)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| The kit's `.exe` is cross-compiled on Linux for `x86_64-pc-windows-gnu` in Docker (`bench/windows/cross`: Arch Linux, rustup 1.100.0, mingw-w64 GCC with the UCRT runtime, vkd3d). Release build 38.3 MB (Linux: 48.4 MB), no mingw DLLs needed (UCRT and system DLLs only). The laptop path is `build.ps1` (MSVC with `fxc.exe`) | No public CI yet; the host has no mingw and no sudo, so toolchains live in containers only | GitHub Actions on `windows-latest` once the public repository exists | Low |
| GPUI's DirectX shaders compile without `fxc.exe` through vkd3d-shader 2.1 (`vkd3d-compiler -x hlsl -b dxbc-tpf`, Wine project, LGPL): a build tool only, never linked or shipped. All 16 shader stages compile. **Not verified on Windows yet:** vkd3d's DXBC has not been run by a real D3D11 driver; the kit run is the check, and `build.ps1` (fxc) is the fallback | `fxc.exe` ships only in the Windows SDK; running it under Wine needs that SDK | Pre-compiled shader blobs from the laptop checked into the tree | Low |
| `x86_64-pc-windows-msvc` with cargo-xwin downloads Microsoft's CRT and Windows SDK, which needs accepting Microsoft's license. The implementer did not accept it on a relayed message. The owner then approved it directly (2026-11-25), and the controller ran the build at 09c64d8: `dist/duskterm-bench-kit-windows-xwin.zip`. The command is in `bench/windows/README.md` | Licenses are accepted only by the owner | Accept on the relayed message | Low |
| `bench-telemetry` (off by default, never in `default`): with `DT_TELEMETRY_FILE` set, a sampler thread writes JSON lines with private bytes, working set, process CPU, the GPU adapter and every pane's paint time to that local file. It is **not telemetry in the forbidden sense**: a separate opt-in benchmark build, local JSONL only, no network, nothing sent anywhere. Off, every function is an empty `const fn`: no thread, allocation or file. It uses `sysinfo` 0.38 (`system` feature only) for Windows process memory and CPU, since the workspace forbids `unsafe` | Owner asked for in-process figures; external sampling misses paint times | Hand-written Win32 FFI (needs `unsafe`) | Low |
| Bench driver in the same feature: the app follows `DT_BENCH_DRIVER`, a file of commands (`action`, `send`, `module`, `resize`, `mark`, `quit`), polled every 100 ms, and acknowledges each by line number only, so typed paths never reach the telemetry file | SendKeys needs focus and breaks on managed desktops; a localhost port would be network | UI Automation | Low |
| `run.ps1` targets Windows PowerShell 5.1 (managed PCs may lack PowerShell 7), reads system and load figures through CIM classes (not `Get-Counter`, whose counter paths are localized on an Italian Windows), and scrubs the profile, temp and kit paths and the user, host and domain names from everything it writes | No personal data in result files | — | Low |
| The release `.exe` uses the Windows GUI subsystem (no console window); debug builds keep the console. Redirected stdout and stderr still work | A console window opened next to DuskTerm | — | Low |
| Windows portability fixes found by the first cross build: SSH agent login and agent forwarding use the OpenSSH named pipe given in `SSH_AUTH_SOCK` on Windows (no default pipe yet); X11 forwarding to a Unix socket is refused there (Windows X servers use TCP); the MCP server has no listener on Windows yet (its bridge uses a Unix socket) and logs that once | First Windows compile of the whole app | — | Low |

## Pre-benchmark realism (2026-11-26)

| Choice | Why | Alternative | Cost to reverse |
|---|---|---|---|
| Serial automatic reconnect (controller ruling): a lost port retries with backoff (1 s doubling to 10 s) under the default "Auto" unless the session ended cleanly, and always under "Reconnect"; never under "Keep" or "Close", nor after a disconnect by hand until the next connect. **Differs from Tabby**, which retries only under "Reconnect" | An unplugged board should come back without a key press on the default profile | Tabby's rule only | Low |
| Accepted serial race: Enter accepted at the very instant the port dies can lose that one line (the writer fails after the editor handed it over). A line is never sent twice. Enter on a port already known to be lost keeps the line pending and shows "Port closed" | Closing the window would need the writer to hand converted bytes back to the editor | Writer returns failed lines to the editor | Low |
| A serial session stopped by the app (tab closed, or replaced by a reconnect) does not report an end, so its late reader exit cannot end the next connection | Found in the Task 3 review | Generation counter in the pane | Low |
| Connection toolbar (Task 3b): pinned by default, as Tabby's `pinTerminalToolbar` default `true`; the pin is shared by the window's panes and kept in memory only (not written to disk) | Tabby's default; no new on-disk format | Persist it in the config | Low |
| Tabby's toast notices ("Disconnect", "Reconnect") for the tab menu and the `disconnect-tab` / `reconnect-tab` hotkeys are written as a line in the pane: DuskTerm has no toast area | Visible where the action happened | A toast component | Low |
| The toolbar's "Ports" lists the profile's forwarded ports (read only). Tabby's modal also adds and removes forwards on the live session, which DuskTerm cannot do yet | Honest view of what runs; no new connection code | Live port forwarding editor | Medium |
| Every connection gets its own gated sink: once the app stops it (Disconnect, or Reconnect on an open session) its late output and end are dropped, for SSH and Telnet as for serial. A disconnect by hand also cancels an attempt still connecting | Reconnect on an open SSH or Telnet session would otherwise see the old session's end close the new one | Per-module stop flags | Low |
| `reconnect-tab` and `disconnect-tab` (Tabby's hotkeys, already listed) now act through the same paths as the toolbar | Same entry point, no extra code path | Leave them unhandled | Low |
| Release tags and manifest versions refuse leading zeros (`01.2.0`), as in semver (Task 11 review). This tightens the phase 0 regex `^[0-9]+\.[0-9]+\.[0-9]+$`, which accepted them | Two spellings of one version could compare equal while naming different tags | Keep the looser regex | Low |
| The updater refuses a manifest size over 512 MiB before downloading, streams with a cap one byte past the size, and on Linux treats any binary under `/usr` or `/opt` (including `/usr/local`) as package-managed: it only notifies there | The binary budget is 60 MB; a hand-installed `/usr/local` binary is root-owned anyway | Per-tool ownership checks only | Low |
| Updater UI (Task 13): Tabby's wording wins over the brief's "Download and restart". The question is Tabby's message box "Installing the update will close all tabs and restart DuskTerm." (Tabby's string with the product name changed, in DuskTerm's catalog) with Tabby's "Update" and "Cancel", starting on Update as Tabby's `defaultId: 0`. "Automatic Updates" (Tabby's title) switches the daily check at start; it never installs without the question, so its description is DuskTerm's own | Tabby's wording rule; installing without asking would close the user's tabs | Tabby's "install automatically" | Low |
| The Updates block (heading, "Automatic Updates", "Update feed", "Check for updates" with the last check time) shows on the Application page only while the module is on. Off, the page has no updater row at all (the earlier disabled "Automatic Updates" placeholder is gone) | Disabled modules show no UI | Keep the placeholder | Low |
| A completed check writes `last_check` (Unix seconds) to `[module_settings.updater]` whatever it found; a failed check writes nothing, so the next start tries again | The schedule counts checks that reached the feed | Count attempts | Low |
| The restart saves the session, gives up its lock and starts the same binary with the same arguments, then quits, so the new process reopens the tabs. On Windows the old binary stays at `.old` until the next start's cleanup | The brief's restart; the session lock would otherwise stop the new process from restoring | Restart without the session | Low |
| `cleanup_old` also sweeps `.duskterm-update-*` and `.duskterm-probe-*` files beside the binary when the process id in the name is not this process and (Linux) is not running. On Windows a file another process still writes cannot be deleted, so it stays | A killed download must not leave a 30 MB file forever | Sweep by age | Low |
| Download stalls: every network read waits at most 60 s (`READ_TIMEOUT`, ureq's per-read timeout), so a slow but steady download is never cut; the feed check waits 30 s per read. The download also stops between chunks when the module is turned off | A stalled server must not hold the worker forever | One global timeout, which would cut slow links | Low |
| The `updater_ui.sh` flow signs its local feed with a throwaway ed25519 key made by `openssl` inside the container; the app trusts it only through `DUSKTERM_TEST_UPDATER_KEY`, a hook that exists only with `test-hooks`. The "newer" binary is the same program with bytes appended; after the restart the test build passes `DUSKTERM_TEST_VERSION` to the new process so it reports the installed version (a flow cannot build a second version). The flow never reads `.private/` | Flows must not depend on the dev key | Sign with the dev key through `cargo xtask updater-sign` | Low |
| The Windows kit records `"updater": {"enabled", "url_set", "checked"}` from its own config after the run; `win-kit check` requires the three booleans and refuses `checked` without `enabled` and `url_set`. The kit never turns the updater on, so a benchmark never reaches the network | The brief | — | Low |
| `dt-mod-stats` is the one crate that relaxes `unsafe_code` from "forbid" to "deny": it has its own `[lints]` copy of the workspace lints, and only its `#[cfg(windows)] mod imp` in `local.rs` allows `unsafe`, for `GetSystemTimes`, `GlobalMemoryStatusEx`, `GetSystemWindowsDirectoryW`, `GetDiskFreeSpaceExW` and `GetIfTable2` through `windows-sys` 0.61 (already in the lock, no new crate). Every block has a `SAFETY` comment, and the interface table is freed by a `Drop` guard on every path. Linux uses the safe `rustix::fs::statvfs`. The forbid rule was itself an autonomous choice; `sysinfo` is ruled out for this module; Windows is the benchmark target, so local stats there must work (controller ruling, Task 17) | Win32 has no safe binding in the lock | `sysinfo`; Windows local stats "not available" | Low |
| Remote stats: the script prints `@@dt-stats@@ os <uname -s>` instead of a bare `uname -s` line, so text a login shell's rc file prints before the command cannot make a Linux server read as not Linux. Linux network totals exclude only `lo`, so `docker0`, `veth*` and bridges are counted and container traffic may count twice; Windows counts hardware, non-filter interfaces | Sturdier detection; the brief's interface rule | Bare `uname -s` first line | Low |
| Stats bar layout: the bar wraps the content area (terminal, settings page or start page) on its side, so with a tab bar on the same side it sits between the tabs and the content, never inside the tab bar or under the window controls; side tab bars, the title bar, the pane's connection toolbar and the terminal padding are untouched. A side bar is 104 px wide with one item per line and the SSH target on top; a top or bottom bar is 22 px tall on one line. Hiding is saved: the palette's "System stats: Show or hide the bar" flips `module_settings.stats.visible`, the "Show stats bar" switch on the settings page (review, 2026-11-26) | Coexists with every tab bar position and the Task 9c insets without changing them | The bar inside the tab bar strip | Low |
| Stats bar config: `module_settings.stats.items` is an ordered list of tables `{ metric = "cpu" | "ram" | "disk" | "net" }`, so Task 18b can add `style`/`color` keys without a migration; the brief's `show` list of names is still read when `items` is missing, and the settings page writes `items`. Each item is drawn by one function (`item_text`); `format_stats` is the default one-line layout. The bar keeps the last 60 values of the current source, only while it shows, for graphs (owner update via controller, 2026-11-26) | Ready for the customizable bar | Fixed fields | Low |
| Stats sampling: local samples on a GPUI timer (first at once, then every `interval_s`), skipped while the window is minimized; GPUI had no minimized state, so the vendored GPUI gained `Window::is_minimized` (X11 `_NET_WM_STATE_HIDDEN`, Windows `IsIconic`, `false` where the platform cannot tell, as Wayland). A sample whose shown text is unchanged costs no frame. Local snapshots are read on the GPUI background executor and applied on the UI thread, so Win32 calls never cost frame time. Every local pane is one source (the machine), so switching local tabs keeps the samples and history; a failed local source retries when the focus moves. A remote source runs one `dt-stats-ssh` thread per open exec channel with a current-thread Tokio runtime (Tokio is already linked through the SSH module), because the channel stream must be read and dropped inside one. On close it sends EOF, drops the stream and waits (2 s at most) until the close task the drop spawned has run, so repeated focus switches cannot leave channels open against OpenSSH's MaxSessions; the thread exists only while an SSH tab has the focus and the bar shows. Failure (exec refused, EOF, non-Linux, no sample within 3 × interval + 10 s) shows "Not available" and is not retried for the same pane and session; a focus change or a reconnect starts over | Idle CPU budget; no retry storm | Polling `/proc` while minimized; a shared runtime | Low |
| Stats review fixes (Task 17 findings): `RemoteReader::finish` reports `StatsError::Unavailable` on EOF before or after the OS line; an OS marker glued after a MOTD without newline is still found, while a traced `printf` line is noise; busy CPU time is capped at the total; disk use is `used / (used + available)` as `df` (Snapshot's `disk_total_kib` is now used + available); a failing Windows interface table zeroes only the network rates (`Snapshot::net_ok`); `remote_command` runs the script as `exec sh -c '<script>' dt-stats <s>` with `'\''` quoting, tested under `sh` and `bash`. The crate's `[lints]` already mirrored the workspace table (rust `unsafe_code`, clippy `pedantic`, `unwrap_used`, `expect_used`) except the `unsafe_code` ruling | Task 17 review | — | Low |
| Stats metrics (Task 18b): `dt_mod_stats::Metric` has the brief's 16 metrics plus `Net` (both directions as `↓ rx ↑ tx`), so Task 18's `net` items load unchanged. `CpuPerCore`'s value is the busiest core; its gauge draws one column per core (64 kept inline so `Stats` stays `Copy`). Temperature is the CPU package sensor when a thermal zone or hwmon chip is named so (`x86_pkg_temp`, `coretemp`, `k10temp`, …), else the hottest zone; battery is the mean of every battery's capacity. Disk IO sums whole disks from `/proc/diskstats` (partitions, loop, zram, dm, md left out). Windows: swap is the page file from `K32GetPerformanceInfo`'s commit charge (an approximation, as Task Manager's "Committed"), processes from the same call, uptime from `GetTickCount64`, battery from `GetSystemPowerStatus`; load, per-core, disk IO and temperature need PDH, NtQuerySystemInformation or WMI, so they are "not available". A sample reads only the sources its `Needs` name (from the items shown); the remote script gets them as a lowercase letter list in `$2` (`cmnd` when missing or not plain letters) | Idle cost proportional to the items; no new crate | `sysinfo`; reading every source always | Low |
| Stats bar editor (Task 18b): config items are `{ metric, style, color, label }` with `style` `number`, `sparkline`, `gauge` or `number+sparkline` and `color` `#RRGGBB` or `auto`; a missing or bad key takes its default and each metric shows once. The editor sits under the System stats rows, replacing Task 18's four switches: a preview of a window with the bar on its side, drawn by the bar's own `strip`/`render_item` with the bar's live values (one renderer, two places), a palette of the metrics not shown (drag in or click to add; drag an item back to remove), and the selected item's style buttons, color swatch (Task 9d's `ColorPicker` inline) with Auto, label field and Remove. Every change is saved at once. Keyboard: Enter on "Bar items" gives the editor the keyboard; Tab through items then palette, arrows move the item, Enter edits (then Left/Right style, C color, A accent, L label), Delete removes, Escape gives it back; "Reset to default" is a row. Sparklines draw at most 60 one-pixel quads from an inline array; a bar with a graph repaints once per sample, a numbers-only bar only when its text changes. Order, style, color and label changes keep the samples and history; a server restarts its script only when the sources change | Owner request, 2026-11-26 | A separate dialog; a second renderer for the preview | Low |
| UI themes (Task 4c, controller ruling at review): config schema version 2. The v1 to v2 migration in `dt-config/src/migrate.rs` changes a saved `appearance.theme = "Follow the color scheme"` (version 1 wrote that default into every config) to "Dusk Raccoon" once, and the store keeps a `config.toml.v1.bak` as for every migration; a version 2 config keeps "Follow the color scheme" when the user chooses it again. Saved "Dusk" / "Dusk Light" load as "Dusk Raccoon" / "Light Raccoon" through `sanitize`. Under the owner's themes the bar is the background, so the active tab takes the surface (`Theme::active_tab`); the settings sidebar and settings cards (`content_box`, 8 px padding outside the 600 px content) take the surface under every theme | The owner sees the new default; the brief's surface mapping | Mapping Follow in `sanitize` (would block choosing it again) | Low |
| Containers (Task 20): the `docker` module (id kept) is shown as "Containers" with the command "Containers: Open" (`docker.open` kept, so bindings keep working). `lxc` is read as LXD's client (`lxc list --format csv -c ns`, `lxc exec <name> -- sh`, as the plan says), not the classic `lxc-*` tools. A host's runtimes are found and listed in one SSH exec (`command -v` per CLI, stdout between marks, the first stderr line after the end mark); local CLIs are found on `PATH` and listed side by side with a 5 s limit each. A list that fails shows "<runtime>: <first error line>" as a row; a guest name that starts with `-` or holds control characters is skipped. The profile selector lists only this machine's guests (a host's need its SSH tab focused) | One round trip per host; no blocking list when the selector opens | One exec per runtime; host guests in the selector | Low |
| AI harnesses (Task 21): the catalog holds only commands read in each harness's official docs or repository on 2026-11-26 (`docs/harnesses.md`). The plan's names moved upstream: pi is `earendil-works/pi` (formerly `badlogic/pi-mono`, npm `@earendil-works/pi-coding-agent`) and OpenCode's current docs are V2 (`opencode.ai/v2/install`, npm `@opencode/cli`). OpenCode documents `opencode mcp add <name> -- <command>`, so Connect is a command, not the plan's expected config snippet. DeepSeek Harness (developer preview) documents no install, update, terminal profile shipped by default or MCP command: those are "not available"; only detection and `dsh --version` work. OpenCode on Windows: install "not available" (its docs: "Windows package managers are not supported"). Connect uses each harness's default scope (Claude Code local, Gemini project, pi user, Codex global, OpenCode project) and runs in the focused tab's folder. Pipelines run through the shell the docs name (`sh -c`, `powershell`); the card highlights Cancel first, as the MCP approvals | No guessing (owner); a stray Enter must not install software | User scope flags (`--scope user`); a config snippet for OpenCode | Low |
