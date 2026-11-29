# Switchable built-in features: short design

Date: 2026-11-29. Status: approved by the owner on 2026-11-29.

## Intent

The owner wants every optional feature to be a module that can be turned off, to keep the
interface clean and save memory, with only what most users need on by default.

## Decisions

- Default states (owner): only `Updates` turns on among today's off modules; every other
  existing module keeps its default.
- New modules, switchable in Settings like the existing ones:
  - off by default (owner): serial, Gist sync, Tabby import;
  - on by default (proposal approved): SSH, SFTP (depends on SSH), Telnet, ZMODEM, quake.
- The vault stays always on: turning it off would hide the saved passwords of connections.
- A disabled module costs no threads, allocations or UI (CLAUDE.md). Its connection type leaves
  the new-tab menu and the settings; saved profiles of that type stay, marked "module X is
  off"; restored tabs of that type are not reopened, and a notice offers to turn the module on.
- Tabby import: on first start the welcome tab checks whether a Tabby configuration exists (one
  file existence check) and, if so, shows "Import from Tabby", which turns the module on and
  opens the import. The user can turn it off afterwards.
- Turning off Gist sync stops syncing and keeps its settings.

## Approaches

One sensible way: the existing module registry (`dt-module-api` manifest, `module_enabled`
gating, `apply_config`), as tmux, Containers and the AI modules already use. A separate
mechanism, or compile-time features only, would not let users switch at run time.

## Honest limit

The code stays in the binary; a disabled module saves only what it allocates while active.

## Left to the builder

Manifest ids, descriptions, `estimated_kib` values, and where each gate sits, following the
existing modules.
