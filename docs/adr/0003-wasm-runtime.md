# ADR 0003: WASM plugin runtime

Status: **Accepted by the owner on 2026-11-23.** Third-party plugins stay in scope. Date: 2026-11-23.

## Context

WebAssembly is used only as a sandbox for third-party plugins inside the native app. DuskTerm has no
web runtime. The kickoff requires a versioned WIT interface, capability permissions, memory and CPU
limits, crash isolation, and no cost until an external plugin is enabled.

## Measurements

Medians of 10 runs, `measured`:

| Metric | wasmtime 51 | wasmi 2.0 |
|---|---:|---:|
| Binary added | 15.09 MB | 2.97 MB |
| Engine RSS | 2.07 MiB | 0.12 MiB |
| First module RSS | 7.50 MiB | 0.75 MiB |
| Compile | 1,160 µs | 28 µs |
| Instantiate | 2.7 µs | 1.5 µs |
| Host-to-guest call | 10 ns | 64 ns |
| 50M-iteration guest loop | 29 ms | 117 ms |
| Memory limit, trap isolation, runaway stop | Pass | Pass |
| Component model and WIT | **Yes** | **No** |

## Decision

Use **wasmtime** behind a separate cargo feature, because WIT and the component model are explicit
requirements and wasmi does not support them. Initialize it only when an external plugin is enabled.
Implementation is deferred to Phase 7.

## Consequences

- A plugin-enabled build adds about 15 MB, and using a plugin costs about 10 MiB of RSS.
- Builds without the feature pay nothing.
- The guest used WAT, so WIT bindings from a Rust guest remain unproven until Phase 7.
- If the WIT requirement is dropped, wasmi becomes the better choice for size and memory.

Data: `results/wasm.json`.
