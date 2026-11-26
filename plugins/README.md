# DuskTerm plugins

Third-party plugins are WebAssembly components that run in DuskTerm's sandbox (wasmtime, ADR
0003), built against the versioned interface `crates/dt-wasm-host/wit/plugin.wit`
(`duskterm:plugin@0.1.0`).

A plugin can add commands to the command palette, answer them with a message or with text
typed into the active pane, and see the output of finished commands. Typing and reading need
the `terminal-input` and `terminal-output` permissions. A plugin asks for them in `plugin.toml`;
the user grants each one, and a permission that is not granted does not apply.

Every key of `plugin.toml` (`id`, `name`, `version`, `api`, `entry`, `permissions`,
`description`, `homepage`, `min_duskterm`) is documented in
[`docs/plugin-manifest.md`](../docs/plugin-manifest.md), with what DuskTerm writes in
`install.toml` and what stays in the user's config.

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

## Publish

Commit `plugin.toml` and the built component (at the path `entry` names) to a git repository
and tag the release `X.Y.Z`. DuskTerm installs from the repository's URL: it fetches the highest
`X.Y.Z` tag (or a branch, tag or commit you name), reads only those two files, checks the
component in the sandbox, and never builds or runs anything from the repository. HTTPS URLs need
no `git`; SSH URLs need `git` on `PATH`.

## Install by hand

Copy `plugin.toml` and `plugin.wasm` into `<data dir>/plugins/<id>/` (on Linux
`~/.local/share/duskterm/plugins/hello/`), turn the plugin on under Settings, Plugins, and grant
its permissions in the config:

```toml
[modules]
"plugin:hello" = true

[module_settings."plugin:hello"]
granted = ["terminal-input", "terminal-output"]
```
