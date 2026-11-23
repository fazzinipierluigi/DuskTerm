# ADR 0004: Module API

Status: **Accepted by the owner on 2026-11-23.** Date: 2026-11-23.

## Context

Everything outside the base terminal must be a module, and a disabled module must cost no threads,
allocations or UI. Statically linked code that never runs stays out of RAM through demand paging, so the
real cost is runtime state.

## Options

- **Static modules with lazy activation (chosen).** No dynamic loading and no stable Rust ABI needed.
- **Dynamic libraries.** Rust has no stable ABI, and unloading is unsafe in practice.
- **Everything as WASM.** Adds a runtime to the core and limits native access.

## Decision

- Each module exposes a `'static` `ModuleManifest` with id, dependencies and activation events.
- `Registry` calls `activate` only for an **enabled** module when one of its events fires.
- `ActiveModule::deactivate` releases all module state. `ModuleContext` tracks contributions per module
  and removes them automatically.
- Enabling is hot and stays inert until the next event. Disabling first deactivates active dependents.
- Unknown dependencies and dependency cycles are rejected at registry creation.
- One failing module does not block others. `dispatch` activates the rest and returns all failures.
- `activate` returns a typed error instead of the kickoff's `anyhow::Result`, so the stable API crate
  does not expose `anyhow`.

## Evidence

`spikes/module-api` passes 10 tests, `measured`:

- A disabled module gets no `activate` call, even when its event fires, and has no thread.
- A disabled module adds at most 120 KiB of process RSS, which is mostly registry and allocator noise.
- The active positive control with an 8 MiB buffer adds about 8.3 MiB.
- Deactivation stops the thread, frees the buffer and removes contributed commands.

## Consequences

- Adding a module means one crate and one registry entry.
- Modules must not spawn work before `activate`. The isolation test must run for every real module.
- UI contribution points are not implemented yet and must be designed with GPUI in Phase 3.
