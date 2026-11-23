//! Module API spike: static manifests, lazy activation and hot enable/disable.

pub mod sample;

use std::collections::{HashMap, HashSet};
use thiserror::Error;

/// Event that may activate an enabled module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Activation {
    OnStartup,
    OnCommand(&'static str),
    OnProfileType(&'static str),
    OnSetting(&'static str),
}

/// Declarative settings description, built only when the settings page needs it.
#[derive(Clone, Debug, Default)]
pub struct SettingsSchema {
    pub keys: Vec<&'static str>,
}

/// Static module description. Reading it allocates nothing.
#[derive(Debug)]
pub struct ModuleManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub depends_on: &'static [&'static str],
    pub activation: &'static [Activation],
    pub default_enabled: bool,
    pub settings_schema: Option<fn() -> SettingsSchema>,
}

#[derive(Debug, Error)]
pub enum ModuleError {
    #[error("unknown module: {0}")]
    Unknown(String),
    #[error("module {module} depends on unknown module {dependency}")]
    UnknownDependency { module: &'static str, dependency: &'static str },
    #[error("dependency cycle involving module {0}")]
    Cycle(&'static str),
    #[error("{} module(s) failed to activate", .0.len())]
    Activations(Vec<ModuleError>),
    #[error("module {module} failed to activate: {message}")]
    Activation { module: &'static str, message: String },
}

/// A module that can be activated. Implementations hold no runtime state until then.
pub trait Module: Send + Sync + 'static {
    fn manifest(&self) -> &'static ModuleManifest;
    /// # Errors
    /// Returns a message if the module cannot start.
    fn activate(&self, cx: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String>;
}

/// Runtime state of an activated module.
pub trait ActiveModule: Send {
    /// Releases all tasks, buffers and UI owned by the module.
    fn deactivate(self: Box<Self>, cx: &mut ModuleContext);
}

/// Extension points. Contributions are tracked per module and removed on deactivation.
#[derive(Default)]
pub struct ModuleContext {
    owner: Option<&'static str>,
    commands: Vec<(&'static str, &'static str)>,
}

impl ModuleContext {
    pub fn register_command(&mut self, command: &'static str) {
        if let Some(owner) = self.owner {
            self.commands.push((owner, command));
        }
    }

    #[must_use]
    pub fn commands(&self) -> Vec<&'static str> {
        self.commands.iter().map(|(_, command)| *command).collect()
    }

    fn release(&mut self, owner: &str) {
        self.commands.retain(|(module, _)| *module != owner);
    }
}

/// Owns module lifecycle and enforces isolation of disabled modules.
pub struct Registry {
    modules: Vec<&'static dyn Module>,
    index: HashMap<&'static str, usize>,
    enabled: HashSet<&'static str>,
    active: Vec<(&'static str, Box<dyn ActiveModule>)>,
    context: ModuleContext,
}

impl Registry {
    /// # Errors
    /// Returns an error for unknown modules or dependencies, or a dependency cycle.
    pub fn new(
        modules: Vec<&'static dyn Module>,
        enabled: impl IntoIterator<Item = &'static str>,
    ) -> Result<Self, ModuleError> {
        let index: HashMap<_, _> = modules.iter().enumerate().map(|(i, m)| (m.manifest().id, i)).collect();
        for module in &modules {
            let manifest = module.manifest();
            for &dependency in manifest.depends_on {
                if !index.contains_key(dependency) {
                    return Err(ModuleError::UnknownDependency { module: manifest.id, dependency });
                }
            }
        }
        let registry = Self { modules, index, enabled: HashSet::new(), active: Vec::new(), context: ModuleContext::default() };
        for module in &registry.modules {
            registry.check_cycle(module.manifest().id, &mut Vec::new())?;
        }
        let mut registry = registry;
        for id in enabled {
            registry.enable(id)?;
        }
        Ok(registry)
    }

    fn manifest(&self, id: &str) -> Result<&'static ModuleManifest, ModuleError> {
        self.index.get(id).map(|&i| self.modules[i].manifest()).ok_or_else(|| ModuleError::Unknown(id.to_owned()))
    }

    fn check_cycle(&self, id: &'static str, path: &mut Vec<&'static str>) -> Result<(), ModuleError> {
        if path.contains(&id) {
            return Err(ModuleError::Cycle(id));
        }
        path.push(id);
        for &dependency in self.manifest(id)?.depends_on {
            self.check_cycle(dependency, path)?;
        }
        path.pop();
        Ok(())
    }

    #[must_use]
    pub fn is_active(&self, id: &str) -> bool {
        self.active.iter().any(|(active, _)| *active == id)
    }

    #[must_use]
    pub const fn context(&self) -> &ModuleContext {
        &self.context
    }

    /// # Errors
    /// Returns an error if a module fails to activate.
    pub fn startup(&mut self) -> Result<(), ModuleError> {
        self.dispatch(Activation::OnStartup)
    }

    /// Activates enabled modules that declare `event`. A failure does not block other modules.
    ///
    /// # Errors
    /// Returns an error if a module fails to activate.
    pub fn dispatch(&mut self, event: Activation) -> Result<(), ModuleError> {
        let targets: Vec<&'static str> = self
            .modules
            .iter()
            .map(|module| module.manifest())
            .filter(|manifest| self.enabled.contains(manifest.id) && manifest.activation.contains(&event))
            .map(|manifest| manifest.id)
            .collect();
        let mut failures = Vec::new();
        for id in targets {
            if self.dependencies_enabled(id)?
                && let Err(error) = self.activate(id)
            {
                failures.push(error);
            }
        }
        if failures.is_empty() { Ok(()) } else { Err(ModuleError::Activations(failures)) }
    }

    fn dependencies_enabled(&self, id: &'static str) -> Result<bool, ModuleError> {
        for &dependency in self.manifest(id)?.depends_on {
            if !self.enabled.contains(dependency) || !self.dependencies_enabled(dependency)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn activate(&mut self, id: &'static str) -> Result<(), ModuleError> {
        if self.is_active(id) {
            return Ok(());
        }
        for &dependency in self.manifest(id)?.depends_on {
            self.activate(dependency)?;
        }
        let module = self.modules[self.index[id]];
        self.context.owner = Some(id);
        let result = module.activate(&mut self.context);
        self.context.owner = None;
        match result {
            Ok(active) => {
                self.active.push((id, active));
                Ok(())
            }
            Err(message) => {
                self.context.release(id);
                Err(ModuleError::Activation { module: id, message })
            }
        }
    }

    /// Enables a module. It stays inert until one of its activation events fires.
    ///
    /// # Errors
    /// Returns an error if the module is unknown.
    pub fn enable(&mut self, id: &str) -> Result<(), ModuleError> {
        let manifest = self.manifest(id)?;
        self.enabled.insert(manifest.id);
        Ok(())
    }

    /// Disables a module, first deactivating every active module that depends on it.
    ///
    /// # Errors
    /// Returns an error if the module is unknown.
    pub fn disable(&mut self, id: &str) -> Result<(), ModuleError> {
        let manifest = self.manifest(id)?;
        self.enabled.remove(manifest.id);
        self.deactivate_tree(manifest.id)
    }

    fn deactivate_tree(&mut self, id: &'static str) -> Result<(), ModuleError> {
        let dependents: Vec<&'static str> = self
            .modules
            .iter()
            .map(|module| module.manifest())
            .filter(|manifest| manifest.depends_on.contains(&id))
            .map(|manifest| manifest.id)
            .collect();
        for dependent in dependents {
            self.deactivate_tree(dependent)?;
        }
        if let Some(position) = self.active.iter().position(|(active, _)| *active == id) {
            let (_, module) = self.active.remove(position);
            module.deactivate(&mut self.context);
            self.context.release(id);
        }
        Ok(())
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        while let Some((id, module)) = self.active.pop() {
            module.deactivate(&mut self.context);
            self.context.release(id);
        }
    }
}
