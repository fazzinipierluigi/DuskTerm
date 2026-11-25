# Tabby Settings, Profiles and Profile Selector Implementation Plan

**Status:** Closed on 2026-11-25. Every step is done; gaps are listed in docs/AUTONOMOUS-DECISIONS.md.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The settings tab (every section, every item, and its look), profile management and the profile selector look and behave exactly as Tabby's.

**Architecture:** Pure models in `dt-core` (selector filtering, selector options, quick connect, descriptions, profile groups) carry Tabby's rules and are unit tested. GPUI views in `apps/duskterm` render them with Tabby's layout: a generic selector modal, the profiles settings page, and the edit profile modal with per-kind settings tabs. Config gains Tabby's fields additively.

**Tech Stack:** Rust, GPUI (vendored), TOML config (`dt-config`), Tabler icons.

**Spec:** Owner requests of 2026-11-24: "copy profile management and the profile palette exactly as Tabby's" and "align the settings 1:1 with Tabby, both the look and the available menu items". The reference is Tabby's source under `reference/tabby` (MIT): `tabby-settings/src/components/profilesSettingsTab.component.{pug,ts}`, `editProfileModal.component.pug`, `editProfileGroupModal.component.pug`, `tabby-core/src/components/selectorModal.component.{pug,ts,scss}`, `tabby-core/src/services/profiles.service.ts` (`showProfileSelector`, `selectorOptionForProfile`), `tabby-{ssh,telnet,serial,local}/src/profiles.ts`, `tabby-ssh/src/components/sshProfileSettings.component.pug` and the other `*ProfileSettings.component.pug`.

## Global Constraints

- Texts, order of elements, defaults and keyboard behavior are Tabby's, in English, copied from the reference files above and from `tabby-settings/src/components/settingsTab.component.pug`, `windowSettingsTab`, `vaultSettingsTab`, `configSyncSettingsTab`, `hotkeySettingsTab`, `tabby-terminal/src/components/{terminal,appearance,colorScheme}SettingsTab`, `tabby-ssh/src/components/sshSettingsTab`, `tabby-local/src/components/shellSettingsTab`, `tabby-plugin-manager`.
- Items that exist only on one platform in Tabby (Windows-only, Web-only, macOS-only) appear only on that platform, as in Tabby.
- DuskTerm has no telemetry (project rule): Tabby's "Enable analytics" is not shown. This is the only item left out on purpose.
- Icons are Tabler (owner decision). Tabby's Font Awesome names in profiles (`fas fa-desktop`, ...) map to Tabler icons for display; the stored string is kept unchanged.
- Config stays TOML; new fields are additive with `#[serde(default)]`. Existing `key_file` keeps loading (it becomes the first private key).
- Secrets never go in config or logs: "Set password" writes to the vault or the system keychain through `ssh::save_password`.
- SSH options DuskTerm does not implement yet (proxy command, jump host, SOCKS/HTTP proxy, agent, keyboard-interactive, port forwarding, X11, agent forwarding, keep-alive, ciphers, per-profile colors, input tab) are shown as in Tabby but disabled, with the note "Not supported yet", until the owner decides otherwise.
- `clippy::pedantic`, no `unwrap`/`expect` outside tests, commit trailers as in `CLAUDE.md`, grep staged files for the user name and `Scrivania` before each commit.

## Review Focus

- A profile whose `group` names no existing group (imported or hand-written config) must still show, under a group with that name, and saving it must not lose the group.
- Quick connect input with IPv6 (`[::1]:2222`), a user containing `@`, or a non-numeric port must give Tabby's result or no option, never a crash.
- Deleting a group that still has profiles must ask Tabby's second question and either move them to "Ungrouped" or delete them.
- The selector with zero matches shows only the free-input options; Enter on an empty list does nothing.
- A hidden (blacklisted) profile is absent from the selector but still listed, with the eye-slash mark, in settings.
- A config written by an older DuskTerm (no new keys, or old `flex_tabs`) must open every settings section with Tabby's defaults and keep its values.
- Changing a setting must apply live to open tabs and panes, without restart, as in Tabby; the flows check one live effect per section.

---

### Task 1: Config fields for Tabby's profiles

**Files:**
- Modify: `crates/dt-config/src/schema.rs`, `crates/modules/tabby-import/src/plan.rs`
- Test: `crates/dt-config/tests/config.rs`, `crates/modules/tabby-import/tests/plan.rs`

**Interfaces:**
- Produces in `dt_config`:
  - `ProfileGroup { id: String, name: String, parent: Option<String>, icon: Option<String>, color: Option<String> }`, `Config.groups: Vec<ProfileGroup>`.
  - `Config.profile_blacklist: Vec<String>`, `Config.default_quick_connect: String` (default `"ssh"`).
  - `TerminalSettings.default_profile: Option<String>`, `show_recent_profiles: usize` (default 3), `show_builtin_profiles: bool` (default true).
  - `SessionEnd { Auto, Keep, Reconnect, Close }` (default `Auto`); `ProfileConfig.disable_dynamic_title: bool`, `behavior_on_session_end: SessionEnd`, `clear_on_connect: bool`.
  - `SshAuth { Password, PublicKey, Agent, KeyboardInteractive }`; `SshProfile.auth: Option<SshAuth>` (None is Auto), `SshProfile.private_keys: Vec<String>`; `SshProfile.user` may be empty ("Ask every time").
  - `LocalState.recent_profiles: Vec<String>` (ids, newest first) and `LocalState.collapsed_groups: Vec<String>`.

- [x] **Step 1:** Tests `tabby_profile_defaults` (the defaults above), `key_file_becomes_first_private_key` (`key_file = "~/.ssh/a"` loads as `private_keys == ["~/.ssh/a"]` and saves only `private_keys`), `groups_round_trip`, and in the import tests `imports_groups_blacklist_and_profile_options` (Tabby `groups`, `profileBlacklist`, `terminal.showRecentProfiles`, `behaviorOnSessionEnd`, `disableDynamicTitle`, `options.auth`, `options.privateKeys`). Run `cargo test -p dt-config -p dt-mod-tabby-import`: FAIL to compile.
- [x] **Step 2:** Implement the fields and the import mapping.
- [x] **Step 3:** Run the same command: PASS. Commit `feat(config): Tabby's profile, group and selector settings`.

### Task 2: Selector model

**Files:**
- Create: `crates/dt-core/src/selector.rs`, test `crates/dt-core/tests/selector.rs`

**Interfaces:**
- Produces: `SelectorOption { id: String, name: String, group: Option<String>, description: Option<String>, icon: Option<String>, color: Option<String>, weight: i32, free_input_pattern: Option<String>, free_input_equivalent: Option<String> }`; `filter(options: &[SelectorOption], query: &str) -> Vec<usize>`; `option_text(option, query) -> String` (pattern with `%s` replaced).
- `filter` is Tabby's `onFilterChange`: empty (trimmed) query: all options without a free-input pattern, sorted by weight, then group, then name. Otherwise: fuzzy matches on name, group and description, best first, then the free-input options sorted by weight. Fuzzy match (ruling, as the `fuzzy-search` package): query characters appear in order, case-insensitive; score 1 exact, 2 prefix, 3 substring, 4 subsequence; ties keep input order.

- [x] **Step 1:** Tests `empty_query_sorts_by_weight_group_name_and_hides_free_input`, `query_matches_in_order_and_ranks_exact_first`, `free_input_options_always_follow_matches`, `no_match_leaves_only_free_input`, `option_text_fills_the_pattern`.
- [x] **Step 2:** `cargo test -p dt-core --test selector`: FAIL. Implement. PASS. Commit `feat(core): Tabby's selector filtering`.

### Task 3: Profile options, quick connect and descriptions

**Files:**
- Create: `crates/dt-core/src/profile_selector.rs`, test `crates/dt-core/tests/profile_selector.rs`
- Modify: `crates/dt-core/src/profile_form.rs` (`describe` follows Tabby)

**Interfaces:**
- Consumes: Task 1 config, Task 2 `SelectorOption`.
- Produces:
  - `quick_connect_ssh(query) -> Option<SshProfile>` and `quick_connect_telnet(query) -> Option<TelnetProfile>` with Tabby's parsing (last `@` splits the user; `[host]:port`; `host:port`; default ports 22 and 23); `quick_connect_string(&ProfileConfig) -> Option<String>` (user omitted when `root`, port omitted when default).
  - `describe(&ProfileConfig) -> String`: SSH host; Telnet `host:port`; serial port; local command.
  - `type_label(&ProfileConfig) -> &'static str` ("SSH", "Telnet", "Serial", "" for local) and `TypeColor { Secondary, Info, Success, Warning }` by kind.
  - `group_path(config, group_id) -> Vec<String>` (parent chain; unknown id resolves to itself as a name).
  - `profile_options(config, builtin: &[Profile], recent: &[String]) -> Vec<SelectorOption>`: Recent (icon history, weight `i - (len + 1)`, plus "Clear recent profiles" weight -1), profiles (group path joined by ` 🡒 `, weight 1, built-in ones weight 2 in group "Built-in" when `show_builtin_profiles`, default icon network), templates and blacklisted removed, "Manage profiles" weight 10, and "Quick connect" for SSH and Telnet with pattern `Connect to "%s"...`, description `(SSH)` / `(TELNET)`, weight 0 for `default_quick_connect` else 1. Option ids: `profile:<id>`, `recent:<id>`, `clear-recent`, `manage-profiles`, `quick:ssh`, `quick:telnet`.
  - `base_profile_options(config, builtin) -> Vec<SelectorOption>`: templates "SSH connection", "Telnet session", "Serial connection" in group "Template" (weight 0), existing profiles in group "Duplicate an existing profile" (weight 1), named `{group} / {name}`.
- [x] **Step 1:** Tests for each function, with the Review Focus inputs (`[::1]:2222`, `a@b@host`, `host:abc`).
- [x] **Step 2:** FAIL, implement, PASS. Commit `feat(core): Tabby's profile selector options and quick connect`.

### Task 4: Selector modal view

**Files:**
- Create: `apps/duskterm/src/selector.rs`
- Modify: `apps/duskterm/src/workspace.rs` (`open_profiles`, profile launch, recent list), `apps/duskterm/src/palette.rs` (drop `PaletteKind::Profiles`)

**Interfaces:**
- Consumes: Task 2 and 3.
- Produces: `Selector` entity, `Selector::new(placeholder: &str, options: Vec<SelectorOption>, theme, window, cx)`, event `SelectorEvent::{Chosen { id: String, query: String }, Dismissed}`.
- Layout from `selectorModal.component.{pug,scss}`: top input (large, borderless) with the placeholder, list with padding 10/15 px, bold group headers when the group changes, rows with icon (14 px), title, muted description (hidden when equal to the title), and on the selected row the badges `BACKSPACE ✎` (when `free_input_equivalent` exists, the query is empty and free input exists) and `ENTER →`. Keys: Escape, Up, Down (wrap), PageUp/PageDown (10), Enter, Backspace on an empty query fills the selected option's `free_input_equivalent`.
- Profile selector placeholder `Select profile or enter an address`; choosing records the profile id at the front of `LocalState.recent_profiles` (no duplicates).
- [x] **Step 1:** Unit tests for the key handling on the model (`selected index wraps`, `page keys move 10`, `backspace fills the equivalent`) in `selector.rs` `#[cfg(test)]`.
- [x] **Step 2:** Extend `spikes/baseline/profiles_ui.sh`: `quick_connect_opens_ssh` (type `dusk@127.0.0.1:2222`, Enter on the "Connect to" option, auth reaches the test server), `recent_profile_listed_first`, `manage_profiles_opens_settings`.
- [x] **Step 3:** Implement; unit tests and the flow pass in Docker. Commit `feat(app): Tabby's profile selector`.

### Task 5: Profiles settings page

**Files:**
- Modify: `apps/duskterm/src/settings.rs` (replace `render_profiles`), create `apps/duskterm/src/profiles_page.rs`
- Create: `apps/duskterm/src/message_box.rs` (Tabby's warning box: message, buttons, default and cancel ids)

**Interfaces:**
- Consumes: Tasks 1 to 4, `dt_core::profile_form::{save, delete}`.
- Layout from `profilesSettingsTab.component.pug`: title "Profiles"; tabs "Profiles" and "Advanced". Profiles: "Default profile for new tabs" select (optgroups "Custom Profiles", "Built-in Profiles"); search input with placeholder "Filter" and the "New" dropdown ("New profile", "New profile group"); group tree (folder or folder-open icon, name or "Ungrouped", pencil and trash on hover for named editable groups, collapse saved in `LocalState.collapsed_groups`); rows with icon, name, muted description, play on hover, ⋮ menu (Duplicate, Hide/Show, Delete), type badge, eye-slash when hidden. Groups ordered: Ungrouped first, then by name, built-in last. Filter: `(name + "$" + description)` contains the lowercase query.
- Messages: `Delete "{name}"?` with Delete / Keep (Keep default); for groups with profiles a second box `Delete the group's profiles?` with `Move to "Ungrouped"` / Delete.
- Advanced: "Show recent profiles in selector" (number), "Show built-in profiles in selector" (toggle), "Default "Connect to" type" (SSH, Telnet), "Default profile settings" list (one row per kind; editing per-kind defaults is out of scope for this plan and shown disabled with "Not supported yet").
- Group editor from `editProfileGroupModal.component.pug`: header with the group name; Name, Parent Group (typeahead, placeholder "Ungrouped", no loops), Icon; footer Save / Cancel. A new group starts with an empty name and the folder icon.
- New profile: the base selector of Task 3 ("Select a base profile to use as a template"); a template gives an empty name, a custom base gives `{name} copy`; an empty name on save becomes Tabby's suggested name (SSH `user@host:port`).
- [x] **Step 1:** Flow checks in `profiles_ui.sh`: `new_profile_from_template`, `duplicate_names_copy`, `hide_removes_from_selector`, `delete_asks_delete_or_keep`, `group_delete_moves_profiles`, `group_editor_sets_parent`, `default_profile_opens_on_new_tab`.
- [x] **Step 2:** Implement until the flow passes. Commit `feat(app): Tabby's profiles settings page`.

### Task 6: Edit profile modal and per-kind settings

**Files:**
- Modify: `apps/duskterm/src/profile_editor.rs`, `crates/dt-core/src/profile_form.rs`
- Create: `apps/duskterm/src/profile_settings/{mod,ssh,local,telnet,serial,login_scripts}.rs`

**Interfaces:**
- Consumes: Tasks 1 and 5, `ssh::{load_password, save_password, delete_password}`.
- Layout from `editProfileModal.component.pug`: header with the profile name; left column (one third): Name, Group (typeahead over groups, placeholder "Ungrouped"), Icon (typeahead over Tabler names, preview), Color (placeholder `#000000`), "Disable dynamic tab title" ("Connection name will be used instead"), "When a session ends" (Auto, Keep, Reconnect for connections, Close; Auto shows "Only close the tab when session is explicitly terminated"), "Clear terminal after connection" for connections; right column (two thirds): the kind's tabs; footer "Save" (primary) and "Cancel" (danger).
- SSH tabs from `sshProfileSettings.component.pug`: General (Connection dropdown Direct / Proxy command / Jump host / SOCKS proxy / HTTP proxy with their descriptions; Host; Port placeholder 22; Username placeholder "Ask every time"; Authentication method Auto / Password / Key / Agent / Interactive; Password row "Save a password in the keychain" / "There is a saved password for this connection" with "Set password" / "Forget"; Private keys list with "Add a private key"), Ports, Advanced, Ciphers, Colors, Login scripts, Input. Unsupported controls disabled per Global Constraints. Login scripts edit `login_scripts` (expect, send, regex, optional).
- Local, Telnet and Serial tabs copied the same way from their `*ProfileSettings.component.pug`.
- Behavior: `disable_dynamic_title` keeps the profile name as tab title; `behavior_on_session_end` (Keep shows the end message, Close closes the tab, Reconnect reconnects at once, Auto closes only on a clean exit); `clear_on_connect` clears the screen once connected; `auth` restricts methods (Password: password only; Key: keys only); empty user asks for it at connect.
- [x] **Step 1:** `profile_form` tests for the new fields round-trip and validation (empty user allowed for SSH; private keys list).
- [x] **Step 2:** Flow checks: `ssh_set_password_then_connects_without_prompt`, `forget_removes_saved_password`, `session_end_close_closes_tab`, `disable_dynamic_title_keeps_name`.
- [x] **Step 3:** Implement until tests and flows pass. Commit `feat(app): Tabby's edit profile modal`.

### Task 7: Settings tab shell and form widgets

**Files:**
- Create: `apps/duskterm/src/settings_ui.rs` (widgets), `apps/duskterm/src/settings_sections/mod.rs`
- Modify: `apps/duskterm/src/settings.rs`, `apps/duskterm/src/settings_model.rs`, `apps/duskterm/src/icons.rs`

**Interfaces:**
- Produces widgets used by Tasks 5, 6, 8, 9 and 10: `form_line(title, description: Option<&str>, control)`, `Toggle`, `Select<T>` (dropdown with options and optgroups), `NumberInput`, `RadioGroup` (Tabby's `btn-group` of buttons with icon and label), `ContentBox`, `SectionHeader` (Tabby's `h3`), `NavTabs` (Tabby's `ul.nav-tabs`), and `disabled(control, "Not supported yet")`.
- Produces `SettingsSection { id, title, icon, prioritized, weight }` and the sidebar: vertical pills with icon and title; "Application" first; prioritized sections (Appearance, Profiles & connections, Terminal) sorted by weight then title; a gap; the other sections (Color scheme, Config sync, Hotkeys, Plugins, Shell (Windows only), SSH, Vault, Window) sorted the same way; "Config file" last. Tabby's Font Awesome icons map to Tabler: window-maximize, swatchbook, window-restore, terminal, palette, cloud, keyboard, puzzle, list, world, key, code.
- Keyboard: Tab and Shift+Tab move between controls, Space toggles, arrows change selects and radios, Escape closes the settings tab, as browser forms do in Tabby.

- [x] **Step 1:** Flow `spikes/baseline/settings_ui.sh`: `sidebar_order_matches_tabby` (section titles read through a test hook `DUSKTERM_TEST_DUMP=/tmp/settings.txt` that writes the sidebar titles in order), `toggle_saves_on_click`, `select_saves_choice`, screenshots of each section into `/out`.
- [x] **Step 2:** Implement the widgets and the sidebar; replace the keyboard row list. Flow passes. Commit `feat(app): Tabby's settings tab layout and form widgets`.

### Task 8: Application, Window, Appearance and Color scheme sections

**Files:** Create `apps/duskterm/src/settings_sections/{application,window,appearance,color_scheme}.rs`; modify `crates/dt-config/src/schema.rs`, `crates/modules/tabby-import/src/plan.rs`.

Each item in Tabby's order. **Works** = wired to a setting with live effect; **Disabled** = shown with "Not supported yet".

- Application: logo area with name and version (no update buttons: DuskTerm has no updater); "Application settings": Language (Disabled: English only), Shell integration (Windows only, Disabled), Automatic Updates (Disabled), Debugging (Disabled); "Accessibility": Enable animations (Works: tab and overlay transitions on/off), Minimum contrast ratio (Works, shared with Appearance).
- Window: Theme (Works: built-in UI themes, starting with the current one), Spaciness (Works: UI padding scale), Background type and Opacity (Disabled), Window frame Native / Thin / Full (Works: Native = server decorations, Thin = current client chrome, Full = Thin plus title bar), Hide tray icon and docking items (Disabled), Show profile sidebar (Disabled), Tabs location (Works), Tabs width Dynamic / Fixed (Works, today's `flex_tabs`), Show tabs in fullscreen mode (Works), Hide tab index (Works), Show profile icon on tab (Works), Hide tab options button (Works), Hide tab close button (Works), Close the window after closing the last tab (Works), Pane resize step (Works), Focus follows mouse (Works), Disable GPU acceleration (Disabled), fluent background (Windows only, Disabled).
- Appearance: Font (Works: the font picker below), Enable font ligatures (Works), Normal font weight and Bold font weight (Works where the font has the weight), Terminal background From theme / From color scheme (Works), Cursor shape (Works), Blink cursor (Works), Minimum contrast ratio (Works), Fallback font (Works), Line padding (Works), Custom CSS (Disabled: no web view).
- Font picker (owner request of 2026-11-24, in Appearance): one searchable list with three groups, "Included" (the embedded JetBrains Mono Nerd Font), "Nerd Fonts" (every family of the latest Nerd Fonts release, downloaded on first use) and "System" (installed monospace families from the GPUI text system). Each row previews the family name in that font when available. Choosing a Nerd Font not yet downloaded shows progress in the row, downloads the release zip from `https://github.com/ryanoasis/nerd-fonts/releases/latest/download/<Family>.zip` over the approved HTTP/TLS client, keeps only the `*NerdFontMono-*.ttf` files under the data directory `fonts/<Family>/`, registers them, and applies the font; failures show in the row and keep the current font. The family list is fetched from the release (GitHub API `repos/ryanoasis/nerd-fonts/releases/latest`, asset names) and cached for a day; offline, the cached list or the downloaded families only. Downloaded files are verified as fonts before use. A "Delete" action removes a downloaded family. No download starts without the user choosing a family.
- Color scheme: scheme list with preview as Tabby's, Switch color scheme From system / Always dark / Always light (Works), Generate 256-color palette (Works), Harmonious palette (Works).

- [x] **Step 1:** Config tests for each new field's default and bounds; import tests for their Tabby keys (`appearance.theme`, `appearance.spaciness`, `appearance.frame`, `terminal.cursor`, `terminal.fontWeight`, `terminal.fontWeightBold`, `terminal.minimumContrastRatio`, `terminal.background`, `appearance.colorSchemeMode`, ...).
- [x] **Step 1b:** Font picker tests: `nerd_font_assets_to_families` (asset list to family names), `keeps_only_mono_ttf_from_zip` (a small zip fixture), `rejects_non_font_files`, `font_setting_falls_back_to_embedded_when_missing`. The real download is checked by hand in Task 11, never against the network in tests.
- [x] **Step 2:** Flow checks: one per Works item that has a visible effect (screenshot or window property), e.g. `hide_close_button_hides_it`, `window_frame_native_uses_server_decorations`, `cursor_shape_beam`.
- [x] **Step 3:** Implement until tests and flows pass. Commit per section.

### Task 9: Terminal, Hotkeys, SSH and Shell sections

**Files:** Create `apps/duskterm/src/settings_sections/{terminal,hotkeys,ssh,shell}.rs`; modify config and import as in Task 8.

- Terminal: Frontend (Disabled: one renderer), Scrollback (Works), Draw bold text in bright colors (Works), Sixel graphics support (Disabled); "Keyboard": Scroll on input (Works); "Mouse": Right click (Works), Paste on middle-click (Works), Word separators (Works), Require a key to click links (Works); "Clipboard": Copy on select (Works), Copy with formatting (Works: HTML and plain text), Bracketed paste (Works), Warn on multi-line paste (Works), Replace line breaks with spaces (Works), Trim whitespace and newlines (Works); "Sound": Terminal bell Off / Visual / Audible (Works), Flash taskbar (Works: urgency hint); "Startup": Auto-open a terminal on app start (Works), Restore terminal tabs on app start (Works); "Windows" (Windows only, Disabled).
- Hotkeys: Tabby's table (filter input, rows with action name and its key chips, add and remove chips by recording), grouped and ordered as Tabby's hotkey list.
- SSH: Warn when closing active connections (Works), Verify host keys when connecting (Works), WinSCP path (Windows only, Disabled), Agent type and Agent pipe path (Disabled), Override X11 display (Disabled).
- Shell (Windows only): Use bundled ConPTY (Disabled).

- [x] **Step 1:** Tests: config defaults and import keys; paste transforms (`replace_line_breaks`, `trim_whitespace`) as unit tests in `dt-core::paste`.
- [x] **Step 2:** Flow checks: `copy_with_formatting_offers_html`, `trim_on_paste`, `auto_open_off_starts_empty`, `hotkey_recorded_in_table`, `warn_on_close_ssh_asks`.
- [x] **Step 3:** Implement until tests and flows pass. Commit per section.

### Task 10: Vault, Config sync, Plugins and Config file sections

**Files:** Create `apps/duskterm/src/settings_sections/{vault,config_sync,plugins,config_file}.rs`.

- Vault: Tabby's layout: state, "Change the master passphrase", "Erase the Vault", the secrets list with Show / Rename / Replace / Export / Delete per secret, "Encrypt config file" (Disabled: the format is the owner's approved one and has no config encryption yet).
- Config sync: Sync host, Secret sync token, the note "Config sync requires an instance of the Tabby Web service." replaced by DuskTerm's Gist sync wording, Configs list, Sync automatically, Sync hotkeys, Sync window settings, Sync Vault (all Disabled until the Gist transport exists).
- Plugins: Tabby's installed list and search, backed by DuskTerm's modules and WASM plugins; enable and disable work, install from the network is Disabled.
- Config file: "Config file" editor with "Save and apply", "Invalid syntax" message, "Show config file"; "Defaults" read-only view.

- [x] **Step 1:** Flow checks: `vault_secret_rename`, `config_editor_saves_and_applies`, `config_editor_rejects_invalid_syntax`, `module_toggle_from_plugins`.
- [x] **Step 2:** Implement until the flows pass. Commit per section.

### Task 10b: Localization and import gaps (owner, 2026-11-25)

- [x] **Step 1:** String catalog in `dt-core::i18n` (English and Italian), `appearance.language` in config, imported from Tabby's `language`; Language row in Application works. Tests: missing keys fall back to English, every Italian key exists in English.
- [x] **Step 2:** Settings pages, menus, selector and dialogs read their strings from the catalog. Flow screenshot with Italian.
- [x] **Step 3:** Import `enableWelcomeTab`, `profileDefaults` (per-kind defaults applied to profiles without their own value), `toggle-window` and `insert-new-line` hotkeys. Tests in `tabby-import`.

### Task 11: Verification

- [x] fmt, clippy (default and minimal features), all tests, all Docker flows (`phase2_ui`, `phase4_ssh`, `connections`, `profiles_ui`, `settings_ui`, `zmodem_ui`), idle memory, binary size against the 35 MB budget, screenshots of every settings section, the selector, the profiles page and the editor for the owner to compare with Tabby. List every Disabled item in the handoff. Record rulings in `docs/AUTONOMOUS-DECISIONS.md`.
