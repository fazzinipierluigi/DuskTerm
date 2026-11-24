# Tabby Profiles and Profile Selector Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Profile management in settings and the profile selector look and behave exactly as Tabby's.

**Architecture:** Pure models in `dt-core` (selector filtering, selector options, quick connect, descriptions, profile groups) carry Tabby's rules and are unit tested. GPUI views in `apps/duskterm` render them with Tabby's layout: a generic selector modal, the profiles settings page, and the edit profile modal with per-kind settings tabs. Config gains Tabby's fields additively.

**Tech Stack:** Rust, GPUI (vendored), TOML config (`dt-config`), Tabler icons.

**Spec:** Owner request of 2026-11-24 ("copy profile management and the profile palette exactly as Tabby's"). The reference is Tabby's source under `reference/tabby` (MIT): `tabby-settings/src/components/profilesSettingsTab.component.{pug,ts}`, `editProfileModal.component.pug`, `editProfileGroupModal.component.pug`, `tabby-core/src/components/selectorModal.component.{pug,ts,scss}`, `tabby-core/src/services/profiles.service.ts` (`showProfileSelector`, `selectorOptionForProfile`), `tabby-{ssh,telnet,serial,local}/src/profiles.ts`, `tabby-ssh/src/components/sshProfileSettings.component.pug` and the other `*ProfileSettings.component.pug`.

## Global Constraints

- Texts, order of elements, defaults and keyboard behavior are Tabby's, in English, copied from the reference files above.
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

- [ ] **Step 1:** Tests `tabby_profile_defaults` (the defaults above), `key_file_becomes_first_private_key` (`key_file = "~/.ssh/a"` loads as `private_keys == ["~/.ssh/a"]` and saves only `private_keys`), `groups_round_trip`, and in the import tests `imports_groups_blacklist_and_profile_options` (Tabby `groups`, `profileBlacklist`, `terminal.showRecentProfiles`, `behaviorOnSessionEnd`, `disableDynamicTitle`, `options.auth`, `options.privateKeys`). Run `cargo test -p dt-config -p dt-mod-tabby-import`: FAIL to compile.
- [ ] **Step 2:** Implement the fields and the import mapping.
- [ ] **Step 3:** Run the same command: PASS. Commit `feat(config): Tabby's profile, group and selector settings`.

### Task 2: Selector model

**Files:**
- Create: `crates/dt-core/src/selector.rs`, test `crates/dt-core/tests/selector.rs`

**Interfaces:**
- Produces: `SelectorOption { id: String, name: String, group: Option<String>, description: Option<String>, icon: Option<String>, color: Option<String>, weight: i32, free_input_pattern: Option<String>, free_input_equivalent: Option<String> }`; `filter(options: &[SelectorOption], query: &str) -> Vec<usize>`; `option_text(option, query) -> String` (pattern with `%s` replaced).
- `filter` is Tabby's `onFilterChange`: empty (trimmed) query: all options without a free-input pattern, sorted by weight, then group, then name. Otherwise: fuzzy matches on name, group and description, best first, then the free-input options sorted by weight. Fuzzy match (ruling, as the `fuzzy-search` package): query characters appear in order, case-insensitive; score 1 exact, 2 prefix, 3 substring, 4 subsequence; ties keep input order.

- [ ] **Step 1:** Tests `empty_query_sorts_by_weight_group_name_and_hides_free_input`, `query_matches_in_order_and_ranks_exact_first`, `free_input_options_always_follow_matches`, `no_match_leaves_only_free_input`, `option_text_fills_the_pattern`.
- [ ] **Step 2:** `cargo test -p dt-core --test selector`: FAIL. Implement. PASS. Commit `feat(core): Tabby's selector filtering`.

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
- [ ] **Step 1:** Tests for each function, with the Review Focus inputs (`[::1]:2222`, `a@b@host`, `host:abc`).
- [ ] **Step 2:** FAIL, implement, PASS. Commit `feat(core): Tabby's profile selector options and quick connect`.

### Task 4: Selector modal view

**Files:**
- Create: `apps/duskterm/src/selector.rs`
- Modify: `apps/duskterm/src/workspace.rs` (`open_profiles`, profile launch, recent list), `apps/duskterm/src/palette.rs` (drop `PaletteKind::Profiles`)

**Interfaces:**
- Consumes: Task 2 and 3.
- Produces: `Selector` entity, `Selector::new(placeholder: &str, options: Vec<SelectorOption>, theme, window, cx)`, event `SelectorEvent::{Chosen { id: String, query: String }, Dismissed}`.
- Layout from `selectorModal.component.{pug,scss}`: top input (large, borderless) with the placeholder, list with padding 10/15 px, bold group headers when the group changes, rows with icon (14 px), title, muted description (hidden when equal to the title), and on the selected row the badges `BACKSPACE ✎` (when `free_input_equivalent` exists, the query is empty and free input exists) and `ENTER →`. Keys: Escape, Up, Down (wrap), PageUp/PageDown (10), Enter, Backspace on an empty query fills the selected option's `free_input_equivalent`.
- Profile selector placeholder `Select profile or enter an address`; choosing records the profile id at the front of `LocalState.recent_profiles` (no duplicates).
- [ ] **Step 1:** Unit tests for the key handling on the model (`selected index wraps`, `page keys move 10`, `backspace fills the equivalent`) in `selector.rs` `#[cfg(test)]`.
- [ ] **Step 2:** Extend `spikes/baseline/profiles_ui.sh`: `quick_connect_opens_ssh` (type `dusk@127.0.0.1:2222`, Enter on the "Connect to" option, auth reaches the test server), `recent_profile_listed_first`, `manage_profiles_opens_settings`.
- [ ] **Step 3:** Implement; unit tests and the flow pass in Docker. Commit `feat(app): Tabby's profile selector`.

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
- [ ] **Step 1:** Flow checks in `profiles_ui.sh`: `new_profile_from_template`, `duplicate_names_copy`, `hide_removes_from_selector`, `delete_asks_delete_or_keep`, `group_delete_moves_profiles`, `group_editor_sets_parent`, `default_profile_opens_on_new_tab`.
- [ ] **Step 2:** Implement until the flow passes. Commit `feat(app): Tabby's profiles settings page`.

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
- [ ] **Step 1:** `profile_form` tests for the new fields round-trip and validation (empty user allowed for SSH; private keys list).
- [ ] **Step 2:** Flow checks: `ssh_set_password_then_connects_without_prompt`, `forget_removes_saved_password`, `session_end_close_closes_tab`, `disable_dynamic_title_keeps_name`.
- [ ] **Step 3:** Implement until tests and flows pass. Commit `feat(app): Tabby's edit profile modal`.

### Task 7: Verification

- [ ] fmt, clippy (default and minimal features), all tests, all Docker flows (`phase2_ui`, `phase4_ssh`, `connections`, `profiles_ui`, `zmodem_ui`), binary size against the 35 MB budget, screenshots of the selector, the profiles page and the editor next to Tabby's layout for the owner. Record rulings in `docs/AUTONOMOUS-DECISIONS.md`.
