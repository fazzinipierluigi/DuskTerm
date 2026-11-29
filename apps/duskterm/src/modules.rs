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
    // Built-in features that the user can turn off (owner, 2026-11-29).
    #[cfg(feature = "ssh")]
    modules.push(&dt_mod_ssh::MODULE);
    #[cfg(feature = "sftp")]
    modules.push(&dt_mod_sftp::MODULE);
    #[cfg(feature = "telnet")]
    modules.push(&dt_mod_telnet::MODULE);
    #[cfg(feature = "serial")]
    modules.push(&dt_mod_serial::MODULE);
    #[cfg(feature = "zmodem")]
    modules.push(&dt_mod_zmodem::MODULE);
    modules.push(&dt_mod_quake::MODULE);
    #[cfg(feature = "sync")]
    modules.push(&dt_mod_sync_gist::MODULE);
    #[cfg(feature = "tabby-import")]
    modules.push(&dt_mod_tabby_import::MODULE);
    modules
}

/// Whether module `id` is on in `config`: its saved switch, else its default. An id that is not
/// a built-in module counts as on.
pub(crate) fn enabled_in(config: &Config, id: &str) -> bool {
    config.modules.get(id).copied().unwrap_or_else(|| {
        builtin()
            .iter()
            .find(|module| module.manifest().id == id)
            .is_none_or(|module| module.manifest().default_enabled)
    })
}

/// The connection kinds ([`dt_core::profile_selector::profile_kind`]) whose module is off.
pub(crate) fn off_kinds(enabled: impl Fn(&str) -> bool) -> Vec<&'static str> {
    ["ssh", "telnet", "serial"]
        .into_iter()
        .filter(|kind| !enabled(kind))
        .collect()
}

/// What a restored tab shows when its connection module is off.
pub(crate) fn module_off_message(kind: &str) -> String {
    let name = match kind {
        "ssh" => "SSH",
        "telnet" => "Telnet",
        "serial" => "Serial",
        other => other,
    };
    dt_core::i18n::tr_with(
        "The {module} module is off: turn it on in Settings, Modules, and open this profile again",
        &[("module", name)],
    )
}

/// The module an action of the hotkey list needs, if any: actions of a module that is off are
/// left out of the palette and the hotkeys.
pub(crate) fn action_module(action: &str) -> Option<&'static str> {
    match action {
        "restart-ssh-session" => Some("ssh"),
        "restart-telnet-session" => Some("telnet"),
        "restart-serial-session" => Some("serial"),
        "sync-now" => Some("sync"),
        "toggle-window" => Some("quake"),
        "open-sftp" | "sftp" => Some("sftp"),
        other if other.starts_with("sftp-") => Some("sftp"),
        _ => None,
    }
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

    /// The built-in features that became modules, with the owner's defaults (2026-11-29).
    #[test]
    fn builtin_lists_new_modules_with_defaults() {
        let modules = builtin();
        let default_of = |id: &str| {
            modules
                .iter()
                .find(|module| module.manifest().id == id)
                .map(|module| module.manifest().default_enabled)
        };
        for (id, feature_on, default) in [
            ("ssh", cfg!(feature = "ssh"), true),
            ("sftp", cfg!(feature = "sftp"), true),
            ("telnet", cfg!(feature = "telnet"), true),
            ("zmodem", cfg!(feature = "zmodem"), true),
            ("quake", true, true),
            ("serial", cfg!(feature = "serial"), false),
            ("sync", cfg!(feature = "sync"), false),
            ("tabby-import", cfg!(feature = "tabby-import"), false),
        ] {
            assert_eq!(default_of(id), feature_on.then_some(default), "{id}");
        }
    }

    #[test]
    fn actions_of_disabled_modules_are_hidden() {
        assert_eq!(action_module("sync-now"), Some("sync"));
        assert_eq!(action_module("sftp-upload-files"), Some("sftp"));
        assert_eq!(action_module("open-sftp"), Some("sftp"));
        assert_eq!(action_module("toggle-window"), Some("quake"));
        assert_eq!(action_module("restart-serial-session"), Some("serial"));
        assert_eq!(action_module("new-tab"), None);
        assert_eq!(off_kinds(|id| id != "serial"), ["serial"]);
        assert_eq!(off_kinds(|_| true), Vec::<&str>::new());
    }

    #[cfg(feature = "sftp")]
    #[test]
    fn sftp_needs_ssh() {
        assert_eq!(dt_mod_sftp::MODULE.manifest().depends_on, &["ssh"]);
    }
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
