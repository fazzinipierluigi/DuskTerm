//! The module manifest: lets the user turn this feature off in Settings.
//!
//! The feature's work runs in the app, which checks the module's state before it starts any of
//! it; activating the module itself does nothing.

use dt_module_api::{ActiveModule, CommandOutcome, Module, ModuleContext, ModuleManifest};

/// The module id.
pub const ID: &str = "tabby-import";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "Import from Tabby",
    description: "Import profiles, settings and passwords from Tabby",
    depends_on: &[],
    activation: &[],
    commands: &[],
    default_enabled: false,
    estimated_kib: 64,
};

/// The module the app registers.
pub static MODULE: TabbyImportModule = TabbyImportModule;

/// See [`MODULE`].
pub struct TabbyImportModule;

struct Active;

impl Module for TabbyImportModule {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::None)
    }
}
