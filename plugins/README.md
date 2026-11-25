# DuskTerm plugins

Third-party plugins are WebAssembly components that run in DuskTerm's sandbox (wasmtime, ADR
0003), built against the versioned interface `crates/dt-wasm-host/wit/plugin.wit`
(`duskterm:plugin@0.1.0`).

A plugin can add commands to the command palette, answer them with a message or with text
typed into the active pane, and see the output of finished commands. Typing and reading need
the `terminal-input` and `terminal-output` permissions, declared in `plugin.toml` and shown on
the Plugins page before the plugin is turned on.

Every call runs with a 32 MiB memory cap and a fuel budget: a plugin that loops or crashes
fails that call and is stopped; DuskTerm keeps running.

## Build the example

```sh
rustup target add wasm32-unknown-unknown
cd plugins/hello
cargo build --release --target wasm32-unknown-unknown
cd ../..
cargo xtask plugin-component \
  plugins/hello/target/wasm32-unknown-unknown/release/duskterm_plugin_hello.wasm \
  plugins/hello/plugin.wasm
```

## Install

Copy `plugin.toml` and `plugin.wasm` into `<data dir>/plugins/<name>/` (on Linux
`~/.local/share/duskterm/plugins/hello/`), then turn the plugin on under Settings, Plugins.
