//! The modules compiled into this binary.

use dt_config::Config;
use dt_module_api::{Module, ModuleStatus, Registry};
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
    #[cfg(feature = "auto-sudo")]
    modules.push(&dt_mod_auto_sudo::MODULE);
    #[cfg(feature = "ai")]
    modules.push(&dt_mod_ai::MODULE);
    #[cfg(feature = "linkifier")]
    modules.push(&dt_mod_linkifier::MODULE);
    #[cfg(feature = "search-web")]
    modules.push(&dt_mod_search_web::MODULE);
    #[cfg(feature = "save-output")]
    modules.push(&dt_mod_save_output::MODULE);
    #[cfg(feature = "docker")]
    modules.push(&dt_mod_docker::MODULE);
    #[cfg(feature = "title-control")]
    modules.push(&dt_mod_title_control::MODULE);
    #[cfg(feature = "highlight")]
    modules.push(&dt_mod_highlight::MODULE);
    #[cfg(feature = "workspaces")]
    modules.push(&dt_mod_workspaces::MODULE);
    #[cfg(feature = "mcp-server")]
    modules.push(&dt_mod_mcp_server::MODULE);
    #[cfg(feature = "background")]
    modules.push(&dt_mod_background::MODULE);
    #[cfg(feature = "updater")]
    modules.push(&dt_mod_updater::MODULE);
    #[cfg(feature = "stats")]
    modules.push(&dt_mod_stats::MODULE);
    #[cfg(feature = "tmux")]
    modules.push(&dt_mod_tmux::MODULE);
    #[cfg(feature = "harness")]
    modules.push(&dt_mod_harness::MODULE);
    modules
}

/// Describes a module on the Modules page.
#[must_use]
pub fn state_text(status: &ModuleStatus<'_>) -> String {
    let state = match (status.active, status.enabled) {
        (true, _) => "Active",
        (false, true) => "On, idle",
        (false, false) => "Off",
    };
    let mut text = format!("{state}, about {} KB", status.manifest.estimated_kib);
    if !status.manifest.depends_on.is_empty() {
        text.push_str(", needs ");
        text.push_str(&status.manifest.depends_on.join(", "));
    }
    text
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

#[cfg(test)]
mod tests {
    use super::*;
    use dt_module_api::ModuleManifest;

    static MANIFEST: ModuleManifest = ModuleManifest {
        id: "b",
        name: "B",
        description: "",
        depends_on: &["a", "c"],
        activation: &[],
        commands: &[],
        default_enabled: false,
        estimated_kib: 16,
    };

    #[test]
    fn state_shows_memory_and_dependencies_in_every_state() {
        let row = |enabled, active| {
            state_text(&ModuleStatus {
                manifest: &MANIFEST,
                enabled,
                active,
            })
        };
        assert_eq!(row(false, false), "Off, about 16 KB, needs a, c");
        assert_eq!(row(true, false), "On, idle, about 16 KB, needs a, c");
        assert_eq!(row(true, true), "Active, about 16 KB, needs a, c");
    }
}
