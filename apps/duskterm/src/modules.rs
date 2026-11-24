//! The modules compiled into this binary.

use dt_config::Config;
use dt_module_api::{Module, Registry};
use std::collections::HashMap;

/// Every compiled module. Reading this list starts nothing.
#[must_use]
#[allow(
    unused_mut,
    clippy::vec_init_then_push,
    reason = "the list depends on cargo features"
)]
pub fn builtin() -> Vec<&'static dyn Module> {
    let mut modules: Vec<&'static dyn Module> = Vec::new();
    #[cfg(feature = "quick-cmds")]
    modules.push(&dt_mod_quick_cmds::MODULE);
    modules
}

/// Applies enabled states and settings. Disabled modules are deactivated.
pub fn apply_config(registry: &mut Registry, config: &Config) {
    let settings: HashMap<_, _> = config
        .module_settings
        .iter()
        .map(|(id, table)| (id.clone(), table.clone()))
        .collect();
    registry.set_settings(settings);
    let states: Vec<(String, bool)> = registry
        .status()
        .iter()
        .map(|status| {
            let id = status.manifest.id;
            (
                id.to_owned(),
                config
                    .modules
                    .get(id)
                    .copied()
                    .unwrap_or(status.manifest.default_enabled),
            )
        })
        .collect();
    for (id, enabled) in states {
        if let Err(error) = registry.set_enabled(&id, enabled) {
            tracing::warn!(%error, "could not change module state");
        }
    }
}
