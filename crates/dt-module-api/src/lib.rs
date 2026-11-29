//! Stable module API: manifests, lifecycle and extension points.
//!
//! A module is compiled in but holds no runtime state until an enabled module receives one of its
//! activation events. Reading a manifest allocates nothing.

pub mod shell;

use std::collections::{HashMap, HashSet};
use thiserror::Error;
use toml::Table;

/// Event that may activate an enabled module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Activation {
    OnStartup,
    OnCommand(&'static str),
    OnProfileType(&'static str),
}

/// A command listed in the palette without activating its module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandDecl {
    pub id: &'static str,
    pub title: &'static str,
}

/// Static description of a module.
#[derive(Debug)]
pub struct ModuleManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub depends_on: &'static [&'static str],
    pub activation: &'static [Activation],
    pub commands: &'static [CommandDecl],
    pub default_enabled: bool,
    /// Rough private memory while active, shown on the Modules page.
    pub estimated_kib: u32,
}

/// Module lifecycle failure.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ModuleError {
    #[error("unknown module or command: {0}")]
    Unknown(String),
    #[error("module {0} is disabled")]
    Disabled(String),
    #[error("module {module} needs module {dependency}, which is disabled")]
    DependencyDisabled { module: String, dependency: String },
    #[error("module {module} depends on unknown module {dependency}")]
    UnknownDependency { module: String, dependency: String },
    #[error("dependency cycle involving module {0}")]
    Cycle(String),
    #[error("module {module} failed: {message}")]
    Failed { module: String, message: String },
    #[error("{} module(s) failed to activate", .0.len())]
    Activations(Vec<ModuleError>),
}

/// A selectable result of a module command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PickItem {
    pub label: String,
    pub detail: Option<String>,
    /// Text sent to the focused terminal when chosen.
    pub text: String,
}

/// What the application should do after a module command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandOutcome {
    None,
    Message(String),
    SendText(String),
    Pick(Vec<PickItem>),
}

/// A profile contributed by a module.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileEntry {
    pub id: String,
    pub name: String,
}

/// A module that can be activated. Implementations hold no runtime state until then.
pub trait Module: Send + Sync + 'static {
    fn manifest(&self) -> &ModuleManifest;

    /// Starts the module.
    ///
    /// # Errors
    /// Returns a message if the module cannot start.
    fn activate(&self, cx: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String>;
}

/// Runtime state of an activated module.
pub trait ActiveModule: Send {
    /// Runs a command declared in the manifest.
    ///
    /// # Errors
    /// Returns a message if the command fails.
    fn run_command(
        &mut self,
        command: &str,
        cx: &mut ModuleContext,
    ) -> Result<CommandOutcome, String>;

    /// Releases all tasks and buffers owned by the module.
    fn deactivate(self: Box<Self>, _cx: &mut ModuleContext) {}
}

/// Extension points. Contributions are tracked per module and removed on deactivation.
#[derive(Default)]
pub struct ModuleContext {
    owner: String,
    settings: Table,
    profiles: Vec<(String, ProfileEntry)>,
}

impl ModuleContext {
    /// Settings of the module being called.
    #[must_use]
    pub const fn settings(&self) -> &Table {
        &self.settings
    }

    /// Adds a profile to the selector while the module is active.
    pub fn add_profile(&mut self, profile: ProfileEntry) {
        self.profiles.push((self.owner.clone(), profile));
    }

    fn release(&mut self, owner: &str) {
        self.profiles.retain(|(module, _)| module != owner);
    }
}

/// State of one module for display.
#[derive(Clone, Copy, Debug)]
pub struct ModuleStatus<'a> {
    pub manifest: &'a ModuleManifest,
    pub enabled: bool,
    pub active: bool,
}

/// Owns module lifecycle and keeps disabled modules inert.
pub struct Registry {
    modules: Vec<&'static dyn Module>,
    index: HashMap<&'static str, usize>,
    enabled: HashSet<usize>,
    active: Vec<(usize, Box<dyn ActiveModule>)>,
    settings: HashMap<String, Table>,
    context: ModuleContext,
}

impl Registry {
    /// Builds a registry with every module disabled.
    ///
    /// # Errors
    /// Returns an error for an unknown dependency or a dependency cycle.
    pub fn new(modules: Vec<&'static dyn Module>) -> Result<Self, ModuleError> {
        let mut index = HashMap::with_capacity(modules.len());
        for (position, module) in modules.iter().enumerate() {
            index.insert(static_id(*module), position);
        }
        let registry = Self {
            modules,
            index,
            enabled: HashSet::new(),
            active: Vec::new(),
            settings: HashMap::new(),
            context: ModuleContext::default(),
        };
        for position in 0..registry.modules.len() {
            for dependency in registry.manifest(position).depends_on {
                if !registry.index.contains_key(dependency) {
                    return Err(ModuleError::UnknownDependency {
                        module: registry.manifest(position).id.to_owned(),
                        dependency: (*dependency).to_owned(),
                    });
                }
            }
        }
        for position in 0..registry.modules.len() {
            registry.check_cycle(position, &mut Vec::new())?;
        }
        Ok(registry)
    }

    fn manifest(&self, position: usize) -> &ModuleManifest {
        self.modules[position].manifest()
    }

    fn position(&self, id: &str) -> Result<usize, ModuleError> {
        self.index
            .get(id)
            .copied()
            .ok_or_else(|| ModuleError::Unknown(id.to_owned()))
    }

    fn dependencies(&self, position: usize) -> Vec<usize> {
        self.manifest(position)
            .depends_on
            .iter()
            .filter_map(|id| self.index.get(id).copied())
            .collect()
    }

    fn check_cycle(&self, position: usize, path: &mut Vec<usize>) -> Result<(), ModuleError> {
        if path.contains(&position) {
            return Err(ModuleError::Cycle(self.manifest(position).id.to_owned()));
        }
        path.push(position);
        for dependency in self.dependencies(position) {
            self.check_cycle(dependency, path)?;
        }
        path.pop();
        Ok(())
    }

    /// Replaces the settings given to a module at its next activation.
    pub fn set_settings(&mut self, settings: HashMap<String, Table>) {
        self.settings = settings;
    }

    /// Enables or disables a module. Enabling stays inert until an event fires.
    /// Disabling first deactivates active dependents.
    ///
    /// # Errors
    /// Returns an error if the module is unknown.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), ModuleError> {
        let position = self.position(id)?;
        if enabled {
            self.enabled.insert(position);
        } else {
            self.enabled.remove(&position);
            self.deactivate_tree(position);
        }
        Ok(())
    }

    /// Whether module `id` is on, without allocating (for checks that run on every frame).
    #[must_use]
    pub fn is_enabled(&self, id: &str) -> bool {
        self.index
            .get(id)
            .is_some_and(|position| self.enabled.contains(position))
    }

    #[must_use]
    pub fn is_active(&self, id: &str) -> bool {
        self.index
            .get(id)
            .is_some_and(|position| self.active.iter().any(|(active, _)| active == position))
    }

    /// Fires the startup event.
    ///
    /// # Errors
    /// Returns every activation failure. Other modules still start.
    pub fn startup(&mut self) -> Result<(), ModuleError> {
        self.dispatch(Activation::OnStartup)
    }

    /// Activates enabled modules declaring `event`. A failure does not block the others.
    ///
    /// # Errors
    /// Returns every activation failure.
    pub fn dispatch(&mut self, event: Activation) -> Result<(), ModuleError> {
        let targets: Vec<usize> = (0..self.modules.len())
            .filter(|position| {
                self.enabled.contains(position)
                    && self.manifest(*position).activation.contains(&event)
            })
            .collect();
        let mut failures = Vec::new();
        for position in targets {
            if self.missing_dependency(position).is_none()
                && let Err(error) = self.activate(position)
            {
                failures.push(error);
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(ModuleError::Activations(failures))
        }
    }

    fn missing_dependency(&self, position: usize) -> Option<usize> {
        self.dependencies(position)
            .into_iter()
            .find_map(|dependency| {
                if self.enabled.contains(&dependency) {
                    self.missing_dependency(dependency)
                } else {
                    Some(dependency)
                }
            })
    }

    fn activate(&mut self, position: usize) -> Result<(), ModuleError> {
        if self.active.iter().any(|(active, _)| *active == position) {
            return Ok(());
        }
        for dependency in self.dependencies(position) {
            self.activate(dependency)?;
        }
        let module = self.modules[position];
        let id = module.manifest().id;
        self.enter(id);
        match module.activate(&mut self.context) {
            Ok(active) => {
                self.active.push((position, active));
                Ok(())
            }
            Err(message) => {
                self.context.release(id);
                Err(ModuleError::Failed {
                    module: id.to_owned(),
                    message,
                })
            }
        }
    }

    fn enter(&mut self, id: &str) {
        id.clone_into(&mut self.context.owner);
        self.context.settings = self.settings.get(id).cloned().unwrap_or_default();
    }

    fn deactivate_tree(&mut self, position: usize) {
        let dependents: Vec<usize> = (0..self.modules.len())
            .filter(|other| self.dependencies(*other).contains(&position))
            .collect();
        for dependent in dependents {
            self.deactivate_tree(dependent);
        }
        if let Some(index) = self
            .active
            .iter()
            .position(|(active, _)| *active == position)
        {
            let (_, module) = self.active.remove(index);
            let id = self.modules[position].manifest().id;
            self.enter(id);
            module.deactivate(&mut self.context);
            self.context.release(id);
        }
    }

    /// Commands of enabled modules. This never activates a module.
    #[must_use]
    pub fn commands(&self) -> Vec<CommandDecl> {
        (0..self.modules.len())
            .filter(|position| self.enabled.contains(position))
            .flat_map(|position| self.manifest(position).commands.iter().copied())
            .collect()
    }

    /// Runs a command, activating its module if needed.
    ///
    /// # Errors
    /// Returns an error if the command is unknown, its module is disabled, or it fails.
    pub fn run_command(&mut self, command: &str) -> Result<CommandOutcome, ModuleError> {
        let position = (0..self.modules.len())
            .find(|position| {
                self.manifest(*position)
                    .commands
                    .iter()
                    .any(|decl| decl.id == command)
            })
            .ok_or_else(|| ModuleError::Unknown(command.to_owned()))?;
        let id = self.manifest(position).id;
        if !self.enabled.contains(&position) {
            return Err(ModuleError::Disabled(id.to_owned()));
        }
        if let Some(dependency) = self.missing_dependency(position) {
            return Err(ModuleError::DependencyDisabled {
                module: id.to_owned(),
                dependency: self.manifest(dependency).id.to_owned(),
            });
        }
        self.activate(position)?;
        self.enter(id);
        let Self {
            active, context, ..
        } = self;
        let module = active
            .iter_mut()
            .find(|(active, _)| *active == position)
            .ok_or_else(|| ModuleError::Unknown(command.to_owned()))?;
        module
            .1
            .run_command(command, context)
            .map_err(|message| ModuleError::Failed {
                module: id.to_owned(),
                message,
            })
    }

    /// State of every module.
    #[must_use]
    pub fn status(&self) -> Vec<ModuleStatus<'_>> {
        (0..self.modules.len())
            .map(|position| ModuleStatus {
                manifest: self.manifest(position),
                enabled: self.enabled.contains(&position),
                active: self.active.iter().any(|(active, _)| *active == position),
            })
            .collect()
    }

    /// Profiles contributed by active modules.
    #[must_use]
    pub fn profile_entries(&self) -> Vec<ProfileEntry> {
        self.context
            .profiles
            .iter()
            .map(|(_, profile)| profile.clone())
            .collect()
    }
}

fn static_id(module: &'static dyn Module) -> &'static str {
    module.manifest().id
}

impl Drop for Registry {
    fn drop(&mut self) {
        while let Some((position, module)) = self.active.pop() {
            let id = self.modules[position].manifest().id;
            module.deactivate(&mut self.context);
            self.context.release(id);
        }
    }
}
