//! The module manifest: lets the user turn this feature off in Settings.
//!
//! The feature's work runs in the app, which checks the module's state before it starts any of
//! it; activating the module itself does nothing.

use dt_module_api::{ActiveModule, CommandOutcome, Module, ModuleContext, ModuleManifest};

/// The module id.
pub const ID: &str = "zmodem";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "ZMODEM",
    description: "Send and receive files with rz and sz in any session",
    depends_on: &[],
    activation: &[],
    commands: &[],
    default_enabled: true,
    estimated_kib: 64,
};

/// The module the app registers.
pub static MODULE: ZmodemModule = ZmodemModule;

/// See [`MODULE`].
pub struct ZmodemModule;

struct Active;

impl Module for ZmodemModule {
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
