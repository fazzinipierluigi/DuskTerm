//! Third-party WASM plugins (ADR 0003) in the app: installed in `<data dir>/plugins/<id>/`,
//! listed on the Plugins page with their permissions, and loaded only once enabled, with the
//! permissions the user granted in `[module_settings."plugin:<id>"] granted`. The engine exists
//! only while a plugin is on, so a build with the feature costs nothing until then.
//!
//! Installs and updates fetch on GPUI's background executor, so the installer has no thread of
//! its own and nothing runs until the user asks; Cancel stops the fetch between reads. Every
//! question (install, update, permissions, uninstall, plugin data) goes through the workspace's
//! dialog queue. A plugin's own data, kept for a later install, is `<data dir>/plugin-data/<id>/`.

use crate::message_box::{DialogSpec, Tone};
use crate::palette::{PaletteItem, PaletteKind};
use crate::settings::{ModuleRow, PluginActions, PluginStatus};
use crate::workspace::Workspace;
use dt_core::i18n::{tr, tr_with};
use dt_wasm_host::install::{self, Candidate, GitError, InstallError, RefSpec};
use dt_wasm_host::{Action, LoadedPlugin, Manifest, Permission, PluginError, PluginHost};
use gpui::{Context, SharedString, Window};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The id of a plugin in the module list, in the config's `[modules]` and in the palette.
pub(crate) const PLUGIN_PREFIX: &str = "plugin:";

/// The owner of the installer's dialogs in the workspace queue.
const OWNER: &str = "plugins";

/// Palette ids of the installer's own entries, after [`PLUGIN_PREFIX`]. A plugin id never
/// starts with `@`.
const INSTALL_COMMAND: &str = "@install";
const UPDATE_COMMAND: &str = "@update:";
const UNINSTALL_COMMAND: &str = "@uninstall:";

/// The loaded plugins and the engine they share, and the installer's fetch in progress.
#[derive(Default)]
pub(crate) struct PluginState {
    host: Option<PluginHost>,
    loaded: Vec<LoadedPlugin>,
    /// Plugins that failed to load, by id, with the reason, for the Plugins page.
    failed: Vec<(String, String)>,
    /// The cancel flag of the fetch in progress, if any.
    job: Option<Arc<AtomicBool>>,
    /// What the Plugins page shows about the installer.
    status: PluginStatus,
}

fn plugins_dir() -> PathBuf {
    dt_config::data_dir().join("plugins")
}

/// Where plugins keep their own data, one directory per id.
fn plugin_data_dir() -> PathBuf {
    dt_config::data_dir().join("plugin-data")
}

/// The installed plugin directories, each with its manifest or why it does not read.
/// An update interrupted by a crash is put back first, so its plugin is listed again.
fn installed() -> Vec<(PathBuf, Result<Manifest, PluginError>)> {
    let root = plugins_dir();
    install::recover_interrupted(&root);
    dt_wasm_host::installed(&root)
        .into_iter()
        .map(|dir| {
            let manifest = dt_wasm_host::read_manifest(&dir);
            (dir, manifest)
        })
        .collect()
}

fn installed_ok() -> Vec<(PathBuf, Manifest)> {
    installed()
        .into_iter()
        .filter_map(|(dir, manifest)| manifest.ok().map(|manifest| (dir, manifest)))
        .collect()
}

fn dir_name(dir: &std::path::Path) -> String {
    dir.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// What a permission lets the plugin do, as the Plugins page lists it.
fn permission_name(permission: Permission) -> &'static str {
    match permission {
        Permission::TerminalInput => tr("types into the terminal"),
        Permission::TerminalOutput => tr("reads command output"),
    }
}

/// A permission's checkbox in the install and update cards.
fn permission_check(permission: Permission) -> SharedString {
    SharedString::from(
        match permission {
            Permission::TerminalInput => tr("Type text into the active pane"),
            Permission::TerminalOutput => tr("Read the output of finished commands"),
        }
        .to_owned(),
    )
}

fn names(permissions: &[Permission]) -> String {
    permissions
        .iter()
        .map(|permission| permission_name(*permission))
        .collect::<Vec<_>>()
        .join(", ")
}

fn permissions_text(manifest: &Manifest) -> String {
    if manifest.permissions.is_empty() {
        tr("no permissions").to_owned()
    } else {
        names(&manifest.permissions)
    }
}

/// The user's words for a manifest or plugin failure. The fixed reasons of the manifest check
/// are in the catalog; a TOML parse message stays as the parser wrote it.
fn plugin_error_text(error: &PluginError) -> String {
    let detail = |text: &str| tr(text).to_owned();
    match error {
        PluginError::Read(text) => {
            tr_with("The plugin cannot be read: {detail}", &[("detail", text)])
        }
        PluginError::Manifest(text) => tr_with(
            "plugin.toml is invalid: {detail}",
            &[("detail", &detail(text))],
        ),
        PluginError::Load(text) => tr_with(
            "The plugin is not a DuskTerm plugin component: {detail}",
            &[("detail", text)],
        ),
        PluginError::Crashed(text) => {
            tr_with("The plugin stopped: {detail}", &[("detail", &detail(text))])
        }
        PluginError::Stopped => tr("The plugin was stopped after an earlier failure").to_owned(),
        PluginError::Denied(what) => tr_with(
            "The plugin is not allowed to {detail}",
            &[("detail", &detail(what))],
        ),
    }
}

/// The user's words for an install, update or uninstall failure (`dt-git-fetch` and the
/// installer report in English).
fn install_error_text(error: &InstallError) -> String {
    match error {
        InstallError::Fetch(error) => match error {
            GitError::Http(detail) => tr_with(
                "The repository could not be reached: {detail}",
                &[("detail", detail)],
            ),
            GitError::Protocol(detail) => tr_with(
                "The server answered something unexpected: {detail}",
                &[("detail", detail)],
            ),
            GitError::RefNotFound(name) | GitError::MissingFile(name) => {
                tr_with("{name} was not found in the repository", &[("name", name)])
            }
            GitError::Corrupt(detail) => tr_with(
                "The repository data is damaged: {detail}",
                &[("detail", detail)],
            ),
            GitError::IdMismatch => tr("An object does not match its id").to_owned(),
            GitError::TooLarge => tr("The repository is larger than the allowed size").to_owned(),
            GitError::SshUrl | GitError::Cancelled => tr(match error {
                GitError::SshUrl => "SSH URLs need git; use the repository's HTTPS URL",
                _ => "The download was cancelled",
            })
            .to_owned(),
        },
        InstallError::Plugin(error) => plugin_error_text(error),
        InstallError::NeedsHttps => tr("Use the repository's HTTPS URL").to_owned(),
        InstallError::Git(detail) => tr_with("git failed: {detail}", &[("detail", detail)]),
        InstallError::Exists(id) => tr_with(
            "A plugin with the id {id} is already installed",
            &[("id", id)],
        ),
        InstallError::Io(detail) => tr_with(
            "The plugin cannot be written: {detail}",
            &[("detail", detail)],
        ),
        InstallError::NotInstalled(id) => {
            tr_with("The plugin {id} is not installed", &[("id", id)])
        }
        InstallError::NoSource(id) => tr_with(
            "The plugin {id} was not installed from a repository",
            &[("id", id)],
        ),
        InstallError::IdChanged(id) => {
            tr_with("The repository now holds the plugin {id}", &[("id", id)])
        }
        InstallError::DataStays(path) => {
            tr_with("The plugin's data stays at {path}", &[("path", path)])
        }
    }
}

/// Records an installer event for the flows; nothing without the hook.
fn dump(line: &str) {
    if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_PLUGINS_DUMP") {
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// The first 12 characters of a commit id, as git shows it.
fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

impl PluginState {
    /// Whether a loaded plugin may read command output.
    pub(crate) fn reads_output(&self) -> bool {
        self.loaded
            .iter()
            .any(|plugin| plugin.allows(Permission::TerminalOutput))
    }

    /// Drops the instance of the plugin in `dir`, so its files can be replaced or removed and
    /// the next sync loads it again.
    fn unload(&mut self, dir: &std::path::Path, id: &str) {
        self.loaded.retain(|plugin| plugin.dir != dir);
        self.failed.retain(|(failed, _)| failed != id);
        if self.loaded.is_empty() {
            self.host = None;
        }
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
                Ok(Action::None) | Err(PluginError::Stopped) => {}
                Ok(Action::Notify(text)) => messages.push(format!("{name}: {text}")),
                Ok(Action::TypeText(text)) => {
                    pane.update(cx, |pane, cx| pane.send_user_input(text.into_bytes(), cx));
                }
                Err(error) => messages.push(format!("{name}: {}", plugin_error_text(&error))),
            }
        }
        if let Some(message) = messages.into_iter().next() {
            self.plugin_notice(&message, window, cx);
        }
    }

    fn plugin_notice(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        let items = vec![PaletteItem {
            id: String::new(),
            title: message.to_owned(),
            detail: None,
        }];
        self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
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
        let wanted: Vec<(PathBuf, Manifest, Vec<Permission>)> = installed_ok()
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
                Err(error) => state.failed.push((manifest.id, plugin_error_text(&error))),
            }
        }
    }

    /// Installed plugins as Plugins page rows. A manifest that does not read is still listed,
    /// with the reason, so a plugin never disappears silently; requested permissions the user
    /// has not granted are named.
    pub(crate) fn plugin_rows(&self) -> Vec<ModuleRow> {
        installed()
            .into_iter()
            .map(|(dir, manifest)| {
                let name = dir_name(&dir);
                let updatable = install::read_install_state(&dir).is_some();
                match manifest {
                    Ok(manifest) => self.plugin_row(name, updatable, &manifest),
                    Err(error) => ModuleRow {
                        id: format!("{PLUGIN_PREFIX}{name}"),
                        name: name.clone(),
                        description: String::new(),
                        state: format!("{}: {}", tr("Error"), plugin_error_text(&error)),
                        enabled: false,
                        plugin: Some(PluginActions {
                            dir: name,
                            updatable,
                            loadable: false,
                        }),
                    },
                }
            })
            .collect()
    }

    fn plugin_row(&self, dir: String, updatable: bool, manifest: &Manifest) -> ModuleRow {
        let enabled = self.plugin_enabled(&manifest.id);
        let failure = self
            .plugins
            .failed
            .iter()
            .find(|(id, _)| *id == manifest.id)
            .map(|(_, error)| error.clone());
        let mut state = match (enabled, failure) {
            (_, Some(error)) => format!("{}: {error}", tr("Error")),
            (true, None) => tr("Enabled").to_owned(),
            (false, None) => tr("Disabled").to_owned(),
        };
        let granted = self.plugin_granted(&manifest.id);
        let missing: Vec<Permission> = manifest
            .permissions
            .iter()
            .copied()
            .filter(|permission| !granted.contains(permission))
            .collect();
        if !missing.is_empty() {
            state = format!("{state} · {}: {}", tr("Not granted"), names(&missing));
        }
        ModuleRow {
            id: format!("{PLUGIN_PREFIX}{}", manifest.id),
            name: format!("{} {}", manifest.name, manifest.version),
            description: format!("{} ({})", manifest.description, permissions_text(manifest)),
            state,
            enabled,
            plugin: Some(PluginActions {
                dir,
                updatable,
                loadable: true,
            }),
        }
    }

    /// The commands of loaded plugins, then the installer's entries, for the command palette.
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
        items.push(PaletteItem {
            id: format!("{PLUGIN_PREFIX}{INSTALL_COMMAND}"),
            title: tr("Plugins: Install from repository").to_owned(),
            detail: None,
        });
        for (dir, manifest) in installed() {
            let key = dir_name(&dir);
            let name = manifest.map_or_else(|_| key.clone(), |manifest| manifest.name);
            if install::read_install_state(&dir).is_some() {
                items.push(PaletteItem {
                    id: format!("{PLUGIN_PREFIX}{UPDATE_COMMAND}{key}"),
                    title: tr_with("Plugins: Update {name}", &[("name", &name)]),
                    detail: None,
                });
            }
            items.push(PaletteItem {
                id: format!("{PLUGIN_PREFIX}{UNINSTALL_COMMAND}{key}"),
                title: tr_with("Plugins: Uninstall {name}", &[("name", &name)]),
                detail: None,
            });
        }
        items
    }

    /// Runs `<plugin>:<command>` and does what it answers, or one of the installer's entries.
    pub(crate) fn run_plugin_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if id == INSTALL_COMMAND {
            return self.open_settings_at_plugin_install(window, cx);
        }
        if let Some(dir) = id.strip_prefix(UPDATE_COMMAND) {
            return self.update_plugin(dir.to_owned(), window, cx);
        }
        if let Some(dir) = id.strip_prefix(UNINSTALL_COMMAND) {
            return self.ask_uninstall_plugin(dir.to_owned(), window, cx);
        }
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
            Err(error) => format!("{name}: {}", plugin_error_text(&error)),
        };
        dump(&format!("notice {message}"));
        self.plugin_notice(&message, window, cx);
    }

    /// The installer's state as the Plugins page shows it.
    pub(crate) fn plugin_status(&self) -> PluginStatus {
        self.plugins.status.clone()
    }

    fn set_plugin_status(&mut self, status: PluginStatus, cx: &mut Context<Self>) {
        self.plugins.status = status;
        self.sync_plugin_status(cx);
    }

    fn plugin_result(&mut self, text: String, error: bool, cx: &mut Context<Self>) {
        dump(&format!(
            "{} {text}",
            if error { "error" } else { "notice" }
        ));
        self.set_plugin_status(
            PluginStatus {
                busy: None,
                notice: Some(text),
                error,
            },
            cx,
        );
    }

    /// Starts a fetch: a fresh cancel flag and the spinner's label. `None` while one runs.
    fn start_plugin_job(
        &mut self,
        label: String,
        cx: &mut Context<Self>,
    ) -> Option<Arc<AtomicBool>> {
        if self.plugins.job.is_some() {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.plugins.job = Some(cancel.clone());
        dump(&format!("fetching {label}"));
        self.set_plugin_status(
            PluginStatus {
                busy: Some(label),
                notice: None,
                error: false,
            },
            cx,
        );
        Some(cancel)
    }

    /// The Plugins page's Cancel: the fetch stops at its next read and its result is dropped.
    pub(crate) fn cancel_plugin_job(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.plugins.job.take() {
            cancel.store(true, Ordering::Relaxed);
            self.plugin_result(tr("The download was cancelled").to_owned(), false, cx);
        }
    }

    /// Runs `work` on the background executor with a plugin host and a client that `cancel`
    /// stops, then `done` on the workspace, unless the fetch was cancelled meanwhile: its
    /// candidate is then dropped, which removes its staging directory.
    fn run_plugin_job(
        cancel: Arc<AtomicBool>,
        work: impl FnOnce(&PluginHost, &dt_http::Client) -> Result<Candidate, InstallError>
        + Send
        + 'static,
        done: impl FnOnce(&mut Self, Candidate, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flag = cancel.clone();
        let job = cx.background_executor().spawn(async move {
            let host = PluginHost::new()?;
            let client = dt_http::Client::new().with_cancel(flag);
            work(&host, &client)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                this.plugins.job = None;
                match result {
                    Ok(candidate) => {
                        this.set_plugin_status(PluginStatus::default(), cx);
                        done(this, candidate, window, cx);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "plugin install failed");
                        this.plugin_result(install_error_text(&error), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The Plugins page's "Get": fetches and validates the plugin, then asks.
    pub(crate) fn install_plugin(
        &mut self,
        url: String,
        reference: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = tr_with("Fetching {url}…", &[("url", &url)]);
        let Some(cancel) = self.start_plugin_job(label, cx) else {
            return;
        };
        let spec = if reference.is_empty() {
            RefSpec::LatestTag
        } else {
            RefSpec::Named(reference)
        };
        let root = plugins_dir();
        Self::run_plugin_job(
            cancel,
            move |host, client| install::prepare(host, client, &root, &url, &spec),
            Self::confirm_install,
            window,
            cx,
        );
    }

    /// The card before installing: name, version, source, commit and one unchecked box per
    /// requested permission. Only the ticked ones are granted.
    fn confirm_install(
        &mut self,
        candidate: Candidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let manifest = &candidate.manifest;
        let mut lines = vec![
            (
                SharedString::from(format!("{}: {}", tr("Name"), manifest.name)),
                Tone::Plain,
            ),
            (
                SharedString::from(format!("{}: {}", tr("Version"), manifest.version)),
                Tone::Plain,
            ),
            (
                SharedString::from(format!("{}: {}", tr("Source"), candidate.state.url)),
                Tone::Plain,
            ),
            (
                SharedString::from(format!(
                    "{}: {}",
                    tr("Commit"),
                    short(&candidate.state.commit)
                )),
                Tone::Plain,
            ),
        ];
        lines.push((
            SharedString::from(
                if manifest.permissions.is_empty() {
                    tr("The plugin asks for no permissions.")
                } else {
                    tr("Allow the plugin to:")
                }
                .to_owned(),
            ),
            Tone::Heading,
        ));
        let permissions = manifest.permissions.clone();
        let checks = permissions
            .iter()
            .map(|permission| (permission_check(*permission), false))
            .collect();
        dump(&format!(
            "confirm install {} {} {}",
            manifest.id, manifest.version, candidate.state.commit
        ));
        self.show_dialog(
            DialogSpec {
                message: tr_with("Install the plugin {name}?", &[("name", &manifest.name)]),
                buttons: &["Install", "Cancel"],
                default: 0,
                lines,
                checks,
                owner: Some(OWNER),
            },
            Box::new(move |this, choice, checked, _, cx| {
                if choice != 0 {
                    dump("install cancelled");
                    return;
                }
                let granted = ticked(&permissions, checked);
                this.finish_install(candidate, &granted, cx);
            }),
            window,
            cx,
        );
    }

    fn finish_install(
        &mut self,
        candidate: Candidate,
        granted: &[Permission],
        cx: &mut Context<Self>,
    ) {
        let (id, name, version) = (
            candidate.manifest.id.clone(),
            candidate.manifest.name.clone(),
            candidate.manifest.version.clone(),
        );
        if let Err(error) = install::commit(candidate, &plugins_dir()) {
            self.plugin_result(install_error_text(&error), true, cx);
            return;
        }
        let mut config = self.config.clone();
        config.modules.insert(format!("{PLUGIN_PREFIX}{id}"), true);
        set_granted(&mut config, &id, granted);
        self.commit_config(config, cx);
        self.plugin_result(
            tr_with(
                "{name} {version} is installed",
                &[("name", &name), ("version", &version)],
            ),
            false,
            cx,
        );
    }

    /// A row's or the palette's Update: fetches the newer version, then asks.
    pub(crate) fn update_plugin(
        &mut self,
        dir: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = tr_with("Checking {name} for updates…", &[("name", &dir)]);
        let Some(cancel) = self.start_plugin_job(label, cx) else {
            return;
        };
        let root = plugins_dir();
        let id = dir.clone();
        Self::run_plugin_job(
            cancel,
            move |host, client| install::prepare_update(host, client, &root, &id),
            move |this, candidate, window, cx| this.confirm_update(&dir, candidate, window, cx),
            window,
            cx,
        );
    }

    /// The card before updating: the versions, the source and commit, the permissions that went
    /// away, and one unchecked box per new permission.
    fn confirm_update(
        &mut self,
        dir: &str,
        candidate: Candidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = plugins_dir().join(dir);
        let old_state = install::read_install_state(&path);
        let Ok(old) = dt_wasm_host::read_manifest(&path) else {
            self.plugin_result(
                install_error_text(&InstallError::NotInstalled(dir.to_owned())),
                true,
                cx,
            );
            return;
        };
        let new = &candidate.manifest;
        if old_state.is_some_and(|state| state.commit == candidate.state.commit) {
            let text = tr_with("{name} is up to date", &[("name", &old.name)]);
            self.plugin_result(text, false, cx);
            return;
        }
        let (added, removed) = install::permission_changes(&old, new);
        let mut lines = vec![
            (
                SharedString::from(format!("{}: {}", tr("Source"), candidate.state.url)),
                Tone::Plain,
            ),
            (
                SharedString::from(format!(
                    "{}: {}",
                    tr("Commit"),
                    short(&candidate.state.commit)
                )),
                Tone::Plain,
            ),
        ];
        for permission in &removed {
            lines.push((
                SharedString::from(format!(
                    "{}: {}",
                    tr("No longer asks to"),
                    permission_name(*permission)
                )),
                Tone::Removed,
            ));
        }
        if !added.is_empty() {
            lines.push((
                SharedString::from(tr("The new version also asks to:").to_owned()),
                Tone::Heading,
            ));
        }
        let checks = added
            .iter()
            .map(|permission| (permission_check(*permission), false))
            .collect();
        // Grants of permissions the new version still asks for are kept.
        let kept: Vec<Permission> = self
            .plugin_granted(&old.id)
            .into_iter()
            .filter(|permission| new.permissions.contains(permission))
            .collect();
        dump(&format!(
            "confirm update {} {} {} added {}",
            new.id,
            old.version,
            new.version,
            added.iter().map(|p| p.id()).collect::<Vec<_>>().join(",")
        ));
        let dir = dir.to_owned();
        self.show_dialog(
            DialogSpec {
                message: tr_with(
                    "Update {name} from {old} to {new}?",
                    &[
                        ("name", &old.name),
                        ("old", &old.version),
                        ("new", &new.version),
                    ],
                ),
                buttons: &["Update", "Cancel"],
                default: 0,
                lines,
                checks,
                owner: Some(OWNER),
            },
            Box::new(move |this, choice, checked, _, cx| {
                if choice != 0 {
                    dump("update cancelled");
                    return;
                }
                let mut granted = kept;
                granted.extend(ticked(&added, checked));
                this.finish_update(&dir, candidate, &granted, cx);
            }),
            window,
            cx,
        );
    }

    fn finish_update(
        &mut self,
        dir: &str,
        candidate: Candidate,
        granted: &[Permission],
        cx: &mut Context<Self>,
    ) {
        let (id, name, version) = (
            candidate.manifest.id.clone(),
            candidate.manifest.name.clone(),
            candidate.manifest.version.clone(),
        );
        let root = plugins_dir();
        self.plugins.unload(&root.join(dir), &id);
        let result = install::commit_update(candidate, &root);
        let mut config = self.config.clone();
        if result.is_ok() {
            set_granted(&mut config, &id, granted);
        }
        // Loads the plugin again, the new version or the old one.
        self.commit_config(config, cx);
        match result {
            Ok(()) => self.plugin_result(
                tr_with(
                    "{name} is updated to {version}",
                    &[("name", &name), ("version", &version)],
                ),
                false,
                cx,
            ),
            Err(error) => self.plugin_result(install_error_text(&error), true, cx),
        }
    }

    /// A row's Permissions: the requested permissions with the granted ones ticked.
    pub(crate) fn edit_plugin_permissions(
        &mut self,
        dir: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(manifest) = dt_wasm_host::read_manifest(&plugins_dir().join(dir)) else {
            return;
        };
        if manifest.permissions.is_empty() {
            let text = tr_with(
                "{name} asks for no permissions",
                &[("name", &manifest.name)],
            );
            self.plugin_result(text, false, cx);
            return;
        }
        let granted = self.plugin_granted(&manifest.id);
        let permissions = manifest.permissions.clone();
        let checks = permissions
            .iter()
            .map(|permission| (permission_check(*permission), granted.contains(permission)))
            .collect();
        let id = manifest.id.clone();
        let path = plugins_dir().join(dir);
        self.show_dialog(
            DialogSpec {
                message: tr_with("Allow {name} to:", &[("name", &manifest.name)]),
                buttons: &["Save", "Cancel"],
                default: 0,
                lines: Vec::new(),
                checks,
                owner: Some(OWNER),
            },
            Box::new(move |this, choice, checked, _, cx| {
                if choice != 0 {
                    return;
                }
                let mut config = this.config.clone();
                set_granted(&mut config, &id, &ticked(&permissions, checked));
                // The plugin is loaded again with the new grants.
                this.plugins.unload(&path, &id);
                this.commit_config(config, cx);
            }),
            window,
            cx,
        );
    }

    /// A row's or the palette's Uninstall: asks, then for the plugin's data when it has any.
    pub(crate) fn ask_uninstall_plugin(
        &mut self,
        dir: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = plugins_dir().join(&dir);
        let manifest = dt_wasm_host::read_manifest(&path).ok();
        let name = manifest
            .as_ref()
            .map_or_else(|| dir.clone(), |manifest| manifest.name.clone());
        let id = manifest.map_or_else(|| dir.clone(), |manifest| manifest.id);
        dump(&format!("confirm uninstall {dir}"));
        self.show_dialog(
            DialogSpec {
                message: tr_with("Uninstall {name}?", &[("name", &name)]),
                buttons: &["Uninstall", "Cancel"],
                default: 1,
                lines: Vec::new(),
                checks: Vec::new(),
                owner: Some(OWNER),
            },
            Box::new(move |this, choice, _, window, cx| {
                if choice != 0 {
                    dump("uninstall cancelled");
                    return;
                }
                if !plugin_data_dir().join(&dir).exists() {
                    this.finish_uninstall(&dir, &id, &name, false, cx);
                    return;
                }
                dump(&format!("confirm data {dir}"));
                this.show_dialog(
                    DialogSpec {
                        message: tr_with("Also delete the data {name} saved?", &[("name", &name)]),
                        buttons: &["Delete", "Keep"],
                        default: 1,
                        lines: Vec::new(),
                        checks: Vec::new(),
                        owner: Some(OWNER),
                    },
                    Box::new(move |this, choice, _, _, cx| {
                        this.finish_uninstall(&dir, &id, &name, choice == 0, cx);
                    }),
                    window,
                    cx,
                );
            }),
            window,
            cx,
        );
    }

    fn finish_uninstall(
        &mut self,
        dir: &str,
        id: &str,
        name: &str,
        remove_data: bool,
        cx: &mut Context<Self>,
    ) {
        let root = plugins_dir();
        self.plugins.unload(&root.join(dir), id);
        let result = install::uninstall(&root, &plugin_data_dir(), dir, remove_data);
        match result {
            // Once the directory has moved the plugin is gone: its config goes too, even when
            // its data could not be removed.
            Ok(()) | Err(InstallError::DataStays(_)) => {
                let mut config = self.config.clone();
                install::forget(&mut config.modules, &mut config.module_settings, id);
                self.commit_config(config, cx);
                let done = tr_with("{name} is uninstalled", &[("name", name)]);
                match result {
                    Err(error) => self.plugin_result(
                        format!("{done}. {}", install_error_text(&error)),
                        true,
                        cx,
                    ),
                    Ok(()) => self.plugin_result(done, false, cx),
                }
            }
            Err(error) => {
                // The plugin may still be there: load it again.
                self.sync_plugins();
                self.plugin_result(install_error_text(&error), true, cx);
            }
        }
    }
}

/// The permissions whose box was ticked.
fn ticked(permissions: &[Permission], checked: &[bool]) -> Vec<Permission> {
    permissions
        .iter()
        .zip(checked)
        .filter(|(_, on)| **on)
        .map(|(permission, _)| *permission)
        .collect()
}

fn set_granted(config: &mut dt_config::Config, id: &str, granted: &[Permission]) {
    let list = granted
        .iter()
        .map(|permission| toml::Value::String(permission.id().to_owned()))
        .collect();
    crate::settings_model::set_module_value(
        config,
        &format!("{PLUGIN_PREFIX}{id}"),
        "granted",
        toml::Value::Array(list),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ticked_permissions_are_granted() {
        let asked = [Permission::TerminalInput, Permission::TerminalOutput];
        assert_eq!(ticked(&asked, &[false, false]), []);
        assert_eq!(ticked(&asked, &[false, true]), [Permission::TerminalOutput]);
        // A missing answer is never a grant.
        assert_eq!(ticked(&asked, &[true]), [Permission::TerminalInput]);
    }

    /// The installer's and the manifest check's English reasons have an Italian line, so
    /// `tr` at the display site translates them.
    #[test]
    fn install_reasons_are_in_the_catalog() {
        let catalog = dt_core::i18n::parse_po(include_str!(
            "../../../crates/dt-core/i18n/duskterm-it-IT.po"
        ));
        for reason in [
            "needs a newer DuskTerm",
            "name and version must not be empty",
            "homepage must start with https://",
            "min_duskterm must be X.Y.Z",
            "plugin.toml is not UTF-8",
            "id must be 1 to 64 characters among a-z, 0-9 and -, and not a device name",
            "entry must be a relative path of a-z, A-Z, 0-9, ., _ and - segments, without .. or device names",
            "The download was cancelled",
            "it ran too long",
            "type into the terminal",
            "read terminal output",
        ] {
            assert!(catalog.contains_key(reason), "{reason}");
        }
    }
}
