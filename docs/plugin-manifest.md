# Plugin manifest format

A DuskTerm plugin is a WebAssembly component plus one manifest, `plugin.toml`, at the root of the
plugin's git repository. This document is the complete format of the manifest and of the one file
DuskTerm writes beside it. The code is `crates/dt-wasm-host/src/lib.rs` (`Manifest`) and
`crates/dt-wasm-host/src/install.rs` (`InstallState`, the installer).

The layout follows one rule (owner, 2026-11-26): everything the plugin's author declares is in
`plugin.toml`; only what DuskTerm learns while installing is in `install.toml`; what the user
chooses (which permissions to grant, whether the plugin is on) is in the user's config. This
layout is stable: the public module API builds on it, and any change needs a migration.

## Files

| File | Written by | Content |
| --- | --- | --- |
| `plugin.toml` | The author, in the repository | The manifest, UTF-8 TOML (below). |
| the `entry` file | The author, in the repository | The prebuilt component, `plugin.wasm` unless `entry` says otherwise. |
| `install.toml` | DuskTerm, at install time | Where the plugin came from (below). Absent for a plugin copied by hand. |

An installed plugin is the directory `<data dir>/plugins/<id>/` (on Linux
`~/.local/share/duskterm/plugins/<id>/`) holding exactly these files. Nothing else from the
repository is copied, built or run.

## Keys of `plugin.toml`

| Key | Required | Type | Must contain |
| --- | --- | --- | --- |
| `name` | yes | string | The name shown on the Plugins page. Not empty. |
| `version` | yes | string | The plugin's version, shown beside its name. Not empty; `X.Y.Z` is recommended. |
| `id` | no | string | The plugin's identity: 1 to 64 characters, each one of `a`-`z`, `0`-`9` or `-`, and not a Windows device name (`con`, `prn`, `aux`, `nul`, `com1`-`com9`, `lpt1`-`lpt9`). It names the install directory and the config key `plugin:<id>`, so two plugins with the same id cannot be installed together. Default: the value of `name`, which then must follow the same rule. |
| `api` | no | integer | The plugin API version the component was built for. This build implements `1` (`PLUGIN_API`). A higher value is refused with "needs a newer DuskTerm". Default: `1`. |
| `entry` | no | string | The component's path inside the repository and the plugin directory: `/`-separated segments, each made of `a`-`z`, `A`-`Z`, `0`-`9`, `.`, `_` and `-`, never empty, `.` or `..`, at most 255 characters in all. It cannot be `plugin.toml` or `install.toml` in any letter case. No segment may be a Windows device name (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`, in any case and with any extension, such as `nul.wasm`) or end in `.`. Absolute paths, `\` and drive letters are refused. Default: `plugin.wasm`. |
| `permissions` | no | array of strings | The permissions the plugin asks for, from the table below. The user sees them before installing and grants each one separately; a permission that is not granted does not apply. Default: none. |
| `description` | no | string | One line shown on the Plugins page. Default: empty. |
| `homepage` | no | string | A web page about the plugin. It must start with `https://`. |
| `min_duskterm` | no | string | The oldest DuskTerm version the plugin runs on, exactly `X.Y.Z` (three groups of digits, no `v`, no suffix), for example `"1.4.0"`. A build with a lower version refuses the plugin with "needs a newer DuskTerm". A development build reports version `0.0.0`, so it refuses any `min_duskterm` above that. |

Unknown keys are ignored, so a later format can add optional keys without breaking older builds.
A manifest written before `id`, `api` and `entry` existed (only `name`, `version`, `description`,
`permissions`) reads as `id = name`, `api = 1`, `entry = "plugin.wasm"`.

### Permissions

| Value | Lets the plugin |
| --- | --- |
| `terminal-input` | Type text into the active pane when one of its commands answers with text. |
| `terminal-output` | Receive the output of finished commands (needs shell integration). |

## Example

A complete manifest for a plugin whose component is built into `dist/`:

```toml
id = "word-count"
name = "Word count"
version = "1.2.0"
api = 1
entry = "dist/word_count.wasm"
description = "Counts the words in the last command's output"
permissions = ["terminal-output"]
homepage = "https://example.invalid/word-count"
```

To require a minimum DuskTerm version, add for example `min_duskterm = "1.4.0"`.

## `install.toml`

DuskTerm writes this file, once, when it installs a plugin from a repository. It is the only file
DuskTerm writes in a plugin's directory. All keys are required.

| Key | Type | Content |
| --- | --- | --- |
| `url` | string | The repository URL as the user entered it. |
| `reference` | string | The ref that was installed: `refs/tags/<tag>`, `refs/heads/<branch>`, `HEAD`, or a 40-character commit id when the user gave one. |
| `commit` | string | The installed commit id, 40 lowercase hexadecimal characters. |
| `installed_at` | integer | When it was installed, in seconds since 1970-01-01 UTC. |

Example:

```text
url = "https://example.invalid/word-count.git"
reference = "refs/tags/1.2.0"
commit = "0123456789abcdef0123456789abcdef01234567"
installed_at = 1795651200
```

## In the user's config

The user's choices stay in the user's `config.toml`, never in the plugin's files:

| Key | Type | Content |
| --- | --- | --- |
| `[modules]` `"plugin:<id>"` | boolean | Whether the plugin is on. |
| `[module_settings."plugin:<id>"]` `granted` | array of strings | The permissions the user granted, from the table above. A plugin gets only the permissions it both asks for and was granted. Absent means none. |

Example:

```text
[modules]
"plugin:word-count" = true

[module_settings."plugin:word-count"]
granted = ["terminal-output"]
```

## How an install works

1. The repository is fetched at one commit: the highest `X.Y.Z` tag (an optional leading `v` is
   accepted), else `HEAD`, or the branch, tag or commit id the user gives.
   - `https://` URLs go through DuskTerm's own git client (no `git` needed). It downloads at most
     64 MiB (`FETCH_LIMIT`): every answer and the inflated objects together.
   - SSH URLs (`git@host:path`, `ssh://...`) need `git` on `PATH`; without it the install stops
     with "Use the repository's HTTPS URL". DuskTerm runs `git` without the system or global git
     configuration, with hooks disabled, prompts disabled, only the `ssh` protocol allowed and
     `ssh -o BatchMode=yes` unless `GIT_SSH_COMMAND` is set. It fetches at depth 1 into a bare
     repository and checks nothing out; SSH keys and hosts come from `~/.ssh/config` and the
     SSH agent. Over SSH the 64 MiB limit applies to each file read, not to the fetch itself.
2. `plugin.toml` is read and checked as above, then the `entry` file.
3. Both are written, with `install.toml`, into `<plugins dir>/.staging-<random>/`. The staged
   plugin is loaded in the WASM sandbox to check that the component matches the plugin interface,
   then unloaded.
4. The Plugins page shows a card with the name, version, source URL, commit and one checkbox per
   requested permission, all unchecked. After the user confirms, one rename moves the staging
   directory to `<plugins dir>/<id>/` and only the ticked permissions are written to `granted`.
   An id that is already installed is refused, even when its directory is empty.

The fetch runs off the UI thread with a spinner; Cancel stops it between two reads (over SSH it
stops `git`). A failure at any step (network cut, damaged data, invalid manifest or component,
rename error, cancel) removes the staging directory and leaves the plugins directory as it was.
Directories whose names start with `.` are never listed as plugins. A plugin whose `plugin.toml`
does not read is still listed, with the reason, so it can be uninstalled; requested permissions
that are not granted are named on its row.

## Plugin data

The install directory `<data dir>/plugins/<id>/` holds exactly `plugin.toml`, the `entry`
component and `install.toml`. It belongs to the installer: every update replaces it as a whole
and uninstall removes it, so nothing a plugin writes there would survive. Plugins never write
to it.

Any data a plugin keeps (its settings, caches, storage) lives only in
`<data dir>/plugin-data/<id>/` (on Linux `~/.local/share/duskterm/plugin-data/<id>/`). Updates
never touch that directory. Uninstall removes it only after a second, separate confirmation;
by default it stays for a later install. This rule is permanent: the storage API of the public
module API will point only to `plugin-data/<id>/`.

## Update and uninstall

- Update fetches the URL in `install.toml` again: the same branch when a branch was installed,
  else the highest `X.Y.Z` tag (or `HEAD`). It is staged and validated as an install; the card
  shows the new version, the permissions that went away, and one unchecked box per new
  permission. Grants of permissions the new version still asks for are kept. On confirm the
  installed directory is renamed to `<plugins dir>/.old-<random>/`, the staged one into place,
  then the old one is moved to `.trash-<random>/` and removed; if the second rename fails the old directory is renamed back. A
  plugin copied by hand (no `install.toml`) has no Update.
- Uninstall moves `<plugins dir>/<id>/` aside to `<plugins dir>/.trash-<random>/`, removes it, and removes `[modules] "plugin:<id>"`
  and `[module_settings."plugin:<id>"]` from the config. A plugin's own data,
  `<data dir>/plugin-data/<id>/`, is removed only after a second confirmation.
- An update interrupted between its two renames (a crash, a power cut) leaves the previous
  version in `.old-*` and no `<id>/`: the newest one is renamed back when the plugins are next
  listed, and before every install or update. Uninstall discards any `.old-*` of the plugin, so
  an uninstalled plugin never comes back.
- Other `.staging-*`, `.old-*` and `.trash-*` entries left by a crash are removed by the next
  install or update once they are an hour old, by the creation time in their name; one still in
  use is never touched. If the data cannot be removed, the plugin is still uninstalled and its
  config entries removed; the message says where the data stays.
