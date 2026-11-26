//! Third-party WASM plugins (ADR 0003) in the app: installed in `<data dir>/plugins/<id>/`,
//! listed on the Plugins page with their permissions, and loaded only once enabled, with the
//! permissions the user granted in `[module_settings."plugin:<id>"] granted`. The engine exists
//! only while a plugin is on, so a build with the feature costs nothing until then.

use crate::palette::{PaletteItem, PaletteKind};
use crate::settings::ModuleRow;
use crate::workspace::Workspace;
use dt_core::i18n::tr;
use dt_wasm_host::{Action, LoadedPlugin, Manifest, Permission, PluginHost};
use gpui::{Context, Window};
use std::path::PathBuf;

/// The id of a plugin in the module list, in the config's `[modules]` and in the palette.
pub(crate) const PLUGIN_PREFIX: &str = "plugin:";

/// The loaded plugins and the engine they share.
#[derive(Default)]
pub(crate) struct PluginState {
    host: Option<PluginHost>,
    loaded: Vec<LoadedPlugin>,
    /// Plugins that failed to load, by id, with the reason, for the Plugins page.
    failed: Vec<(String, String)>,
}

fn plugins_dir() -> PathBuf {
    dt_config::data_dir().join("plugins")
}

fn installed() -> Vec<(PathBuf, Manifest)> {
    dt_wasm_host::installed(&plugins_dir())
        .into_iter()
        .filter_map(|dir| dt_wasm_host::read_manifest(&dir).ok().map(|m| (dir, m)))
        .collect()
}

fn permissions_text(manifest: &Manifest) -> String {
    let names: Vec<&str> = manifest
        .permissions
        .iter()
        .map(|permission| match permission {
            Permission::TerminalInput => tr("types into the terminal"),
            Permission::TerminalOutput => tr("reads command output"),
        })
        .collect();
    if names.is_empty() {
        tr("no permissions").to_owned()
    } else {
        names.join(", ")
    }
}

impl PluginState {
    /// Whether a loaded plugin may read command output.
    pub(crate) fn reads_output(&self) -> bool {
        self.loaded
            .iter()
            .any(|plugin| plugin.allows(Permission::TerminalOutput))
    }
}

impl Workspace {
    /// Gives a finished command's output to the plugins allowed to read it.
    pub(crate) fn plugins_on_output(
        &mut self,
        pane: &gpui::Entity<crate::pane::TerminalPane>,
        output: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut messages = Vec::new();
        for plugin in &mut self.plugins.loaded {
            if !plugin.allows(Permission::TerminalOutput) {
                continue;
            }
            let name = plugin.manifest.name.clone();
            let answer = plugin.on_output(output);
            // The kind of answer only: output and messages may hold secrets.
            tracing::info!(plugin = %name, answer = ?answer.as_ref().map(std::mem::discriminant), "output hook");
            match answer {
                Ok(Action::None) | Err(dt_wasm_host::PluginError::Stopped) => {}
                Ok(Action::Notify(text)) => messages.push(format!("{name}: {text}")),
                Ok(Action::TypeText(text)) => {
                    pane.update(cx, |pane, cx| pane.send_user_input(text.into_bytes(), cx));
                }
                Err(error) => messages.push(format!("{name}: {error}")),
            }
        }
        if let Some(message) = messages.into_iter().next() {
            let items = vec![PaletteItem {
                id: String::new(),
                title: message,
                detail: None,
            }];
            self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
        }
    }

    fn plugin_enabled(&self, id: &str) -> bool {
        self.config
            .modules
            .get(&format!("{PLUGIN_PREFIX}{id}"))
            .copied()
            .unwrap_or(false)
    }

    /// The permissions the user granted the plugin `id`; none unless listed.
    fn plugin_granted(&self, id: &str) -> Vec<Permission> {
        crate::settings_model::module_list(&self.config, &format!("{PLUGIN_PREFIX}{id}"), "granted")
            .iter()
            .filter_map(|name| Permission::from_id(name))
            .collect()
    }

    /// Loads newly enabled plugins and drops disabled ones; the engine follows.
    pub(crate) fn sync_plugins(&mut self) {
        let wanted: Vec<(PathBuf, Manifest, Vec<Permission>)> = installed()
            .into_iter()
            .filter(|(_, manifest)| self.plugin_enabled(&manifest.id))
            .map(|(dir, manifest)| {
                let granted = self.plugin_granted(&manifest.id);
                (dir, manifest, granted)
            })
            .collect();
        let state = &mut self.plugins;
        state
            .loaded
            .retain(|plugin| wanted.iter().any(|(dir, _, _)| *dir == plugin.dir));
        state
            .failed
            .retain(|(id, _)| wanted.iter().any(|(_, m, _)| m.id == *id));
        if wanted.is_empty() {
            state.host = None;
            return;
        }
        if state.host.is_none() {
            match PluginHost::new() {
                Ok(host) => state.host = Some(host),
                Err(error) => {
                    tracing::warn!(%error, "the plugin engine cannot start");
                    return;
                }
            }
        }
        let Some(host) = &state.host else { return };
        for (dir, manifest, granted) in wanted {
            let known = state.loaded.iter().any(|plugin| plugin.dir == dir)
                || state.failed.iter().any(|(id, _)| *id == manifest.id);
            if known {
                continue;
            }
            match LoadedPlugin::load(host, &dir, &granted) {
                Ok(plugin) => state.loaded.push(plugin),
                Err(error) => state.failed.push((manifest.id, error.to_string())),
            }
        }
    }

    /// Installed plugins as Plugins page rows.
    pub(crate) fn plugin_rows(&self) -> Vec<ModuleRow> {
        installed()
            .into_iter()
            .map(|(_, manifest)| {
                let enabled = self.plugin_enabled(&manifest.id);
                let failure = self
                    .plugins
                    .failed
                    .iter()
                    .find(|(id, _)| *id == manifest.id)
                    .map(|(_, error)| error.clone());
                let state = match (enabled, failure) {
                    (_, Some(error)) => format!("{}: {error}", tr("Error")),
                    (true, None) => tr("Enabled").to_owned(),
                    (false, None) => tr("Disabled").to_owned(),
                };
                ModuleRow {
                    id: format!("{PLUGIN_PREFIX}{}", manifest.id),
                    name: format!("{} {}", manifest.name, manifest.version),
                    description: format!(
                        "{} ({})",
                        manifest.description,
                        permissions_text(&manifest)
                    ),
                    state,
                    enabled,
                }
            })
            .collect()
    }

    /// The commands of loaded plugins, for the command palette.
    pub(crate) fn plugin_commands(&mut self) -> Vec<PaletteItem> {
        let mut items = Vec::new();
        for plugin in &mut self.plugins.loaded {
            let name = plugin.manifest.name.clone();
            let id = plugin.manifest.id.clone();
            if let Ok(commands) = plugin.commands() {
                items.extend(commands.into_iter().map(|command| PaletteItem {
                    id: format!("{PLUGIN_PREFIX}{id}:{}", command.id),
                    title: command.title,
                    detail: Some(name.clone()),
                }));
            }
        }
        items
    }

    /// Runs `<plugin>:<command>` and does what it answers.
    pub(crate) fn run_plugin_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((plugin_id, command)) = id.split_once(':') else {
            return;
        };
        let Some(plugin) = self
            .plugins
            .loaded
            .iter_mut()
            .find(|plugin| plugin.manifest.id == plugin_id)
        else {
            return;
        };
        let name = plugin.manifest.name.clone();
        let message = match plugin.run_command(command) {
            Ok(Action::None) => return,
            Ok(Action::TypeText(text)) => {
                if let Some(pane) = self.active_pane() {
                    pane.update(cx, |pane, cx| pane.send_user_input(text.into_bytes(), cx));
                }
                return;
            }
            Ok(Action::Notify(text)) => format!("{name}: {text}"),
            Err(error) => format!("{name}: {error}"),
        };
        let items = vec![PaletteItem {
            id: String::new(),
            title: message,
            detail: None,
        }];
        self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
    }
}
