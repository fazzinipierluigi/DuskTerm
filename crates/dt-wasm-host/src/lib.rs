//! `DuskTerm`'s sandbox for third-party plugins (ADR 0003): WASM components on wasmtime, built
//! against the versioned WIT interface in `wit/plugin.wit`.
//!
//! A plugin is a directory with `plugin.toml` (everything its author declares, documented in
//! `docs/plugin-manifest.md`) and the component its `entry` names. [`install`] fetches one from a
//! git repository. Each call runs with a memory cap and a fuel budget, so a runaway or crashing plugin fails its
//! call and is stopped without touching the app. Nothing here runs, and the engine is not even
//! created, until a plugin is enabled.

pub mod install;

use serde::{Deserialize, Serialize};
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

/// The plugin API this build implements. A manifest with a higher `api` needs a newer `DuskTerm`.
pub const PLUGIN_API: u32 = 1;

/// What a plugin may do: requested in its manifest, granted by the user in their config.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    /// Type text into the active pane.
    TerminalInput,
    /// Read the output of finished commands.
    TerminalOutput,
}

impl Permission {
    /// Every permission, in the order they are shown.
    pub const ALL: [Self; 2] = [Self::TerminalInput, Self::TerminalOutput];

    /// The name used in `plugin.toml` and in the user's `granted` list.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::TerminalInput => "terminal-input",
            Self::TerminalOutput => "terminal-output",
        }
    }

    /// The permission named `id`, if any.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|permission| permission.id() == id)
    }
}

/// `plugin.toml`: everything the plugin's author declares. The keys are documented in
/// `docs/plugin-manifest.md`; they are a stable layout and a change needs a migration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(try_from = "RawManifest")]
pub struct Manifest {
    /// `[a-z0-9-]{1,64}`: the install directory's name and the config key `plugin:<id>`.
    pub id: String,
    pub name: String,
    pub version: String,
    /// The plugin API version it was built for.
    pub api: u32,
    /// The component's path inside the plugin directory, `/`-separated.
    pub entry: String,
    /// The permissions it asks for; only those the user grants apply.
    pub permissions: Vec<Permission>,
    pub description: String,
    pub homepage: Option<String>,
    /// The oldest `DuskTerm` version, `X.Y.Z`, it runs on.
    pub min_duskterm: Option<String>,
}

/// `plugin.toml` as written, before defaults and checks.
#[derive(Deserialize)]
struct RawManifest {
    id: Option<String>,
    name: String,
    version: String,
    api: Option<u32>,
    entry: Option<String>,
    #[serde(default)]
    permissions: Vec<Permission>,
    #[serde(default)]
    description: String,
    homepage: Option<String>,
    min_duskterm: Option<String>,
}

impl TryFrom<RawManifest> for Manifest {
    type Error = String;

    fn try_from(raw: RawManifest) -> Result<Self, String> {
        let manifest = Self {
            id: raw.id.unwrap_or_else(|| raw.name.clone()),
            name: raw.name,
            version: raw.version,
            api: raw.api.unwrap_or(1),
            entry: raw.entry.unwrap_or_else(|| "plugin.wasm".to_owned()),
            permissions: raw.permissions,
            description: raw.description,
            homepage: raw.homepage,
            min_duskterm: raw.min_duskterm,
        };
        manifest.check(env!("CARGO_PKG_VERSION"))?;
        Ok(manifest)
    }
}

impl Manifest {
    /// Checks every key, and that a build of version `running` can run the plugin.
    fn check(&self, running: &str) -> Result<(), String> {
        if !valid_id(&self.id) {
            return Err(
                "id must be 1 to 64 characters among a-z, 0-9 and -, and not a device name".into(),
            );
        }
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            return Err("name and version must not be empty".into());
        }
        if !valid_entry(&self.entry) {
            return Err(
                "entry must be a relative path of a-z, A-Z, 0-9, ., _ and - segments, without .. or device names"
                    .into(),
            );
        }
        if self
            .homepage
            .as_ref()
            .is_some_and(|url| !url.starts_with("https://"))
        {
            return Err("homepage must start with https://".into());
        }
        let needed = match &self.min_duskterm {
            Some(text) => Some(version(text).ok_or("min_duskterm must be X.Y.Z")?),
            None => None,
        };
        let running = version(running.split(['-', '+']).next().unwrap_or(running));
        if self.api > PLUGIN_API || needed.is_some_and(|needed| running.is_none_or(|r| needed > r))
        {
            return Err("needs a newer DuskTerm".into());
        }
        Ok(())
    }
}

/// `[a-z0-9-]{1,64}`, never a Windows device name.
fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !windows_reserved(id)
}

/// A name Windows keeps for a device whatever its case and extension (`CON`, `nul.wasm`,
/// `COM1`), or one it cannot keep as written (a trailing `.` or space).
fn windows_reserved(segment: &str) -> bool {
    if segment.ends_with(['.', ' ']) {
        return true;
    }
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && matches!(upper.as_bytes()[3], b'1'..=b'9'))
}

/// A relative `/`-separated path of portable segments, never `.`, `..`, a Windows device name,
/// or the files `DuskTerm` keeps beside it (in any case, for case-insensitive file systems).
fn valid_entry(entry: &str) -> bool {
    !(entry.eq_ignore_ascii_case("plugin.toml") || entry.eq_ignore_ascii_case("install.toml"))
        && entry.len() <= 255
        && entry.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
                && !windows_reserved(segment)
        })
}

/// `X.Y.Z` with decimal groups.
fn version(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.split('.');
    let mut next = || -> Option<u32> {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let parsed = (next()?, next()?, next()?);
    parts.next().is_none().then_some(parsed)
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
    /// The permissions both requested and granted.
    granted: Vec<Permission>,
    store: Store<State>,
    bindings: Plugin_,
    stopped: bool,
}

impl LoadedPlugin {
    /// Loads `dir/plugin.toml` and the component its `entry` names. `granted` is the user's
    /// choice, from their config; the plugin gets only what it both requested and was granted.
    ///
    /// # Errors
    /// When a file is missing or invalid, or the component does not match the interface.
    pub fn load(
        host: &PluginHost,
        dir: &Path,
        granted: &[Permission],
    ) -> Result<Self, PluginError> {
        let manifest = read_manifest(dir)?;
        let bytes = std::fs::read(dir.join(&manifest.entry))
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
                name: manifest.id.clone(),
            },
        );
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(FUEL_PER_CALL)
            .map_err(|error| PluginError::Load(error.to_string()))?;
        let bindings = Plugin_::instantiate(&mut store, &component, &host.linker)
            .map_err(|error| PluginError::Load(error.to_string()))?;
        let granted = manifest
            .permissions
            .iter()
            .copied()
            .filter(|permission| granted.contains(permission))
            .collect();
        Ok(Self {
            manifest,
            dir: dir.to_path_buf(),
            granted,
            store,
            bindings,
            stopped: false,
        })
    }

    /// Whether the plugin requested `permission` and the user granted it.
    #[must_use]
    pub fn allows(&self, permission: Permission) -> bool {
        self.granted.contains(&permission)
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
        let name = self.manifest.id.clone();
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
    parse_manifest(&text)
}

/// Parses and checks the text of a `plugin.toml`.
///
/// # Errors
/// [`PluginError::Manifest`] when it is not valid, or "needs a newer `DuskTerm`" when its `api` or
/// `min_duskterm` is above this build's.
pub fn parse_manifest(text: &str) -> Result<Manifest, PluginError> {
    toml::from_str(text).map_err(|error| PluginError::Manifest(error.message().to_owned()))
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

/// The plugin directories under `root`, each with a `plugin.toml`. Names starting with `.`, such
/// as an install's staging directory, are not plugins.
#[must_use]
pub fn installed(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .filter(|path| path.join("plugin.toml").is_file())
        .collect();
    dirs.sort();
    dirs
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn manifest(extra: &str) -> Manifest {
        toml::from_str::<RawManifest>(&format!("name = \"x\"\nversion = \"1\"\n{extra}"))
            .unwrap()
            .try_into()
            .unwrap()
    }

    #[test]
    fn min_duskterm_compares_with_the_running_version() {
        let mut wants = manifest("");
        wants.min_duskterm = Some("1.4.0".into());
        assert_eq!(wants.check("1.4.0"), Ok(()));
        assert_eq!(wants.check("1.10.0"), Ok(()));
        assert_eq!(wants.check("1.4.0-rc1"), Ok(()));
        assert_eq!(wants.check("1.3.9"), Err("needs a newer DuskTerm".into()));
        assert!(manifest("").check("0.0.0").is_ok());
        let mut bad = manifest("");
        bad.min_duskterm = Some("v1.0".into());
        assert!(bad.check("1.0.0").is_err());
    }

    #[test]
    fn entries_stay_inside_the_plugin() {
        for good in ["plugin.wasm", "dist/a_b-c.wasm", "x"] {
            assert!(valid_entry(good), "{good}");
        }
        for bad in [
            "",
            "/abs.wasm",
            "../x.wasm",
            "a/../b",
            "a//b",
            "./a",
            "a\\b",
            "C:x",
            "plugin.toml",
            "install.toml",
            "a b",
        ] {
            assert!(!valid_entry(bad), "{bad}");
        }
    }
}
