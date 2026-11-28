# Profiling with hotpath

[hotpath](https://hotpath.rs) (MIT/Apache) measures the terminal's hot paths. It is off by
default: without the feature its macros compile to nothing and only two small crates are built.

Instrumented: `main` (the report's span), `Terminal::feed` and `Terminal::resize` in `dt-term`,
`element::capture`, `element::paint` and `GridShaper::shape` in `dt-render`.

```sh
cargo run -p duskterm --release --features hotpath         # timing and threads
cargo run -p duskterm --release --features hotpath-alloc   # allocations too
```

The report prints when the app quits. Useful variables:

- `HOTPATH_OUTPUT_PATH=report.txt` writes it to a file; `HOTPATH_OUTPUT_FORMAT=json` for JSON.
- `HOTPATH_SHUTDOWN_MS=12000` quits after 12 s, for scripted runs in the Xvfb container.
- `HOTPATH_METRICS_SERVER_OFF=1` skips the live metrics server (port 6770).
- `HOTPATH_FOCUS=Terminal` keeps the matching functions only.

To measure another function, add `#[hotpath::measure]` (or `#[hotpath::measure(future = true)]`
on an `async fn`); a crate outside `dt-term` and `dt-render` needs the `hotpath` dependency and
the same two features, chained from `apps/duskterm/Cargo.toml`. Never add them to `default`.

Example, 200,000 lines through `cat` in the Xvfb container (flow profile, llvmpipe), 2026-11-25:
`Terminal::feed` 6,830 calls, 12.5 µs average, 85.7 ms in all; `paint` 52 frames, 486 µs
average, 3.25 ms at P95; `shape` 1,102 calls, 9.5 µs average.

On Windows, the benchmark kit can carry a profiling build: `cargo xtask win-kit --build xwin
--accept-xwin-license --hotpath` adds `duskterm-hotpath.exe` (features `bench-telemetry,hotpath,hotpath-alloc`), and
`run.ps1 -Exe .\duskterm-hotpath.exe` saves one JSON report per level, with the metrics server
off. See `bench/windows/README.md`.
