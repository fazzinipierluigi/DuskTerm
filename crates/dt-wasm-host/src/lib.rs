//! `DuskTerm`'s sandbox for third-party plugins (ADR 0003): WASM components on wasmtime, built
//! against the versioned WIT interface in `wit/plugin.wit`.
//!
//! A plugin is a directory with `plugin.toml` (name, version, permissions) and `plugin.wasm`.
//! Each call runs with a memory cap and a fuel budget, so a runaway or crashing plugin fails its
//! call and is stopped without touching the app. Nothing here runs, and the engine is not even
//! created, until a plugin is enabled.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};

wasmtime::component::bindgen!({
    path: "wit/plugin.wit",
    world: "plugin",
});

/// Memory one plugin may use.
pub const MEMORY_LIMIT: usize = 32 * 1024 * 1024;
/// Work one call may do, in wasmtime fuel units (about one per instruction).
pub const FUEL_PER_CALL: u64 = 500_000_000;

/// What a plugin may do, as granted in its manifest and shown before it is enabled.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    /// Type text into the active pane.
    TerminalInput,
    /// Read the output of finished commands.
    TerminalOutput,
}

/// `plugin.toml`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub permissions: Vec<Permission>,
}

/// Why a plugin failed.
#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("the plugin cannot be read: {0}")]
    Read(String),
    #[error("plugin.toml is invalid: {0}")]
    Manifest(String),
    #[error("the plugin is not a DuskTerm plugin component: {0}")]
    Load(String),
    #[error("the plugin stopped: {0}")]
    Crashed(String),
    #[error("the plugin was stopped after an earlier failure")]
    Stopped,
    #[error("the plugin is not allowed to {0}")]
    Denied(&'static str),
}

struct State {
    limits: StoreLimits,
    name: String,
}

impl duskterm::plugin::host::Host for State {
    fn log(&mut self, message: String) {
        tracing::info!(plugin = %self.name, "{message}");
    }
}

impl duskterm::plugin::types::Host for State {}

/// The engine all plugins share; create it only when the first plugin is enabled.
pub struct PluginHost {
    engine: Engine,
    linker: Linker<State>,
}

impl PluginHost {
    /// # Errors
    /// When wasmtime cannot start.
    pub fn new() -> Result<Self, PluginError> {
        let mut config = Config::new();
        config.consume_fuel(true);
        config.wasm_component_model(true);
        let engine = Engine::new(&config).map_err(|error| PluginError::Load(error.to_string()))?;
        let mut linker = Linker::new(&engine);
        Plugin_::add_to_linker::<State, HasSelf<State>>(&mut linker, |state| state)
            .map_err(|error| PluginError::Load(error.to_string()))?;
        Ok(Self { engine, linker })
    }
}

type Plugin_ = self::Plugin;

/// A loaded plugin.
pub struct LoadedPlugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
    store: Store<State>,
    bindings: Plugin_,
    stopped: bool,
}

impl LoadedPlugin {
    /// Loads `dir/plugin.toml` and `dir/plugin.wasm`.
    ///
    /// # Errors
    /// When a file is missing or invalid, or the component does not match the interface.
    pub fn load(host: &PluginHost, dir: &Path) -> Result<Self, PluginError> {
        let manifest = read_manifest(dir)?;
        let bytes = std::fs::read(dir.join("plugin.wasm"))
            .map_err(|error| PluginError::Read(error.to_string()))?;
        let component = Component::new(&host.engine, &bytes)
            .map_err(|error| PluginError::Load(error.to_string()))?;
        let limits = StoreLimitsBuilder::new()
            .memory_size(MEMORY_LIMIT)
            .instances(4)
            .build();
        let mut store = Store::new(
            &host.engine,
            State {
                limits,
                name: manifest.name.clone(),
            },
        );
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(FUEL_PER_CALL)
            .map_err(|error| PluginError::Load(error.to_string()))?;
        let bindings = Plugin_::instantiate(&mut store, &component, &host.linker)
            .map_err(|error| PluginError::Load(error.to_string()))?;
        Ok(Self {
            manifest,
            dir: dir.to_path_buf(),
            store,
            bindings,
            stopped: false,
        })
    }

    /// Whether the manifest grants `permission`.
    #[must_use]
    pub fn allows(&self, permission: Permission) -> bool {
        self.manifest.permissions.contains(&permission)
    }

    fn call<T>(
        &mut self,
        run: impl FnOnce(&Plugin_, &mut Store<State>) -> wasmtime::Result<T>,
    ) -> Result<T, PluginError> {
        if self.stopped {
            return Err(PluginError::Stopped);
        }
        self.store
            .set_fuel(FUEL_PER_CALL)
            .map_err(|error| PluginError::Crashed(error.to_string()))?;
        let name = self.manifest.name.clone();
        run(&self.bindings, &mut self.store).map_err(|error| {
            // A trap can leave the instance broken: no further calls.
            self.stopped = true;
            tracing::warn!(plugin = %name, "plugin stopped: {error:?}");
            PluginError::Crashed(reason(&error).to_owned())
        })
    }

    /// # Errors
    /// When the plugin traps or runs out of fuel.
    pub fn commands(&mut self) -> Result<Vec<Command>, PluginError> {
        self.call(|bindings, store| bindings.call_commands(store))
    }

    /// Runs a command. A `type-text` answer without `terminal-input` is refused.
    ///
    /// # Errors
    /// When the plugin traps, runs out of fuel, or asks for what it may not do.
    pub fn run_command(&mut self, id: &str) -> Result<Action, PluginError> {
        let action = self.call(|bindings, store| bindings.call_run_command(store, id))?;
        self.checked(action)
    }

    /// Passes a finished command's output, with `terminal-output` only.
    ///
    /// # Errors
    /// When the plugin may not read output, traps, or runs out of fuel.
    pub fn on_output(&mut self, text: &str) -> Result<Action, PluginError> {
        if !self.allows(Permission::TerminalOutput) {
            return Err(PluginError::Denied("read terminal output"));
        }
        let action = self.call(|bindings, store| bindings.call_on_output(store, text))?;
        self.checked(action)
    }

    fn checked(&self, action: Action) -> Result<Action, PluginError> {
        if matches!(action, Action::TypeText(_)) && !self.allows(Permission::TerminalInput) {
            return Err(PluginError::Denied("type into the terminal"));
        }
        Ok(action)
    }
}

/// Reads `dir/plugin.toml` without loading the plugin.
///
/// # Errors
/// When the file is missing or invalid.
pub fn read_manifest(dir: &Path) -> Result<Manifest, PluginError> {
    let text = std::fs::read_to_string(dir.join("plugin.toml"))
        .map_err(|error| PluginError::Read(error.to_string()))?;
    toml::from_str(&text).map_err(|error| PluginError::Manifest(error.message().to_owned()))
}

/// A short reason for the user; the details go to the log.
fn reason(error: &wasmtime::Error) -> &'static str {
    match error.downcast_ref::<wasmtime::Trap>() {
        Some(wasmtime::Trap::OutOfFuel) => "it ran too long",
        Some(wasmtime::Trap::UnreachableCodeReached) => "it crashed, possibly out of memory",
        Some(_) => "it crashed",
        None => "it failed",
    }
}

/// The plugin directories under `root`, each with a `plugin.toml`.
#[must_use]
pub fn installed(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("plugin.toml").is_file())
        .collect();
    dirs.sort();
    dirs
}
