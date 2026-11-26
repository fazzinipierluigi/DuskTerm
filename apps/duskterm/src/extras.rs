//! Module commands whose work happens in the app: searching the selection on the web and
//! saving a pane's output.

#[cfg(any(
    feature = "search-web",
    feature = "save-output",
    feature = "docker",
    feature = "workspaces"
))]
use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;
#[cfg(any(
    feature = "search-web",
    feature = "save-output",
    feature = "docker",
    feature = "workspaces"
))]
use dt_core::i18n::{tr, tr_with};
use gpui::{Context, Window};

impl Workspace {
    /// Runs a module command handled by the app. Returns whether `id` was one.
    #[cfg_attr(
        not(any(
            feature = "search-web",
            feature = "save-output",
            feature = "docker",
            feature = "workspaces",
            feature = "tabby-import"
        )),
        allow(clippy::unused_self)
    )]
    pub(crate) fn run_extra_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match id {
            #[cfg(feature = "search-web")]
            dt_mod_search_web::SEARCH => {
                self.search_web(window, cx);
                true
            }
            #[cfg(feature = "workspaces")]
            dt_mod_workspaces::SAVE => {
                self.open_overlay(
                    PaletteKind::WorkspaceName,
                    Vec::new(),
                    String::new(),
                    window,
                    cx,
                );
                true
            }
            #[cfg(feature = "workspaces")]
            dt_mod_workspaces::OPEN | dt_mod_workspaces::DELETE => {
                let kind = if id == dt_mod_workspaces::OPEN {
                    PaletteKind::WorkspaceOpen
                } else {
                    PaletteKind::WorkspaceDelete
                };
                self.pick_workspace(kind, window, cx);
                true
            }
            #[cfg(feature = "docker")]
            dt_mod_docker::OPEN => {
                Self::list_containers(window, cx);
                true
            }
            #[cfg(feature = "save-output")]
            dt_mod_save_output::SAVE => {
                self.save_output(window, cx);
                true
            }
            #[cfg(feature = "save-output")]
            dt_mod_save_output::START_LOG | dt_mod_save_output::STOP_LOG => {
                self.toggle_log(id == dt_mod_save_output::START_LOG, window, cx);
                true
            }
            _ => {
                let _ = (window, &cx);
                false
            }
        }
    }

    #[cfg(any(
        feature = "search-web",
        feature = "save-output",
        feature = "docker",
        feature = "workspaces"
    ))]
    fn extra_notice(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        let items = vec![PaletteItem {
            id: String::new(),
            title: message.to_owned(),
            detail: None,
        }];
        self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
    }

    #[cfg(feature = "search-web")]
    fn search_web(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self
            .active_pane()
            .and_then(|pane| pane.read(cx).selected_text());
        let Some(query) = selection.filter(|text| !text.trim().is_empty()) else {
            self.extra_notice(tr("Select text in the terminal first."), window, cx);
            return;
        };
        let template = self
            .config
            .module_settings
            .get("search-web")
            .and_then(|table| table.get("url"))
            .and_then(toml::Value::as_str)
            .filter(|url| url.contains("%s"))
            .unwrap_or(dt_mod_search_web::DEFAULT_URL)
            .to_owned();
        crate::open_external(&dt_mod_search_web::search_url(&template, &query), cx);
    }

    #[cfg(feature = "save-output")]
    fn save_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane() else {
            return;
        };
        let lines = pane
            .read(cx)
            .terminal_handle()
            .lock()
            .map_or_else(|_| Vec::new(), |term| term.logical_lines());
        let text = dt_mod_save_output::output_text(&lines);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let name = format!("terminal-output-{stamp}.txt");
        let test_dir = crate::test_hooks::var("DUSKTERM_TEST_PICK").map(std::path::PathBuf::from);
        cx.spawn_in(window, async move |this, cx| {
            let target = if let Some(dir) = test_dir {
                Some(dir.join(&name))
            } else {
                let home = std::env::var_os("HOME")
                    .map_or_else(std::path::PathBuf::new, std::path::PathBuf::from);
                match cx.update(|_, cx| cx.prompt_for_new_path(&home, Some(&name))) {
                    Ok(receiver) => receiver.await.ok().and_then(Result::ok).flatten(),
                    Err(_) => None,
                }
            };
            let Some(target) = target else {
                return;
            };
            let message = match std::fs::write(&target, text) {
                Ok(()) => format!("{} {}", tr("Output saved to"), target.display()),
                Err(error) => format!("{}: {error}", tr("Could not save the output")),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.extra_notice(&message, window, cx);
            });
        })
        .detach();
    }

    /// The folder of output logs: the setting, else `<data dir>/logs`.
    #[cfg(feature = "save-output")]
    pub(crate) fn log_dir(&self) -> std::path::PathBuf {
        self.config
            .module_settings
            .get("save-output")
            .and_then(|table| table.get("log_dir"))
            .and_then(toml::Value::as_str)
            .filter(|dir| !dir.trim().is_empty())
            .map_or_else(
                || dt_config::data_dir().join("logs"),
                |dir| std::path::PathBuf::from(dir.trim()),
            )
    }

    /// Starts logging a new pane when the module's `auto_log` is on. No notice: the pane is new.
    #[cfg(feature = "save-output")]
    pub(crate) fn auto_log(
        &self,
        pane: &gpui::Entity<crate::pane::TerminalPane>,
        cx: &mut Context<Self>,
    ) {
        let on = self
            .config
            .module_settings
            .get("save-output")
            .and_then(|table| table.get("auto_log"))
            .and_then(toml::Value::as_bool)
            .unwrap_or(false);
        if !on || !self.module_enabled("save-output") {
            return;
        }
        let dir = self.log_dir();
        pane.update(cx, |pane, cx| {
            let title = pane.title().to_owned();
            if let Err(error) = pane.start_log(&dir, &title, cx) {
                tracing::warn!(%error, "could not start the output log");
            }
        });
    }

    /// Starts or stops logging the focused pane, and says where the log is.
    #[cfg(feature = "save-output")]
    pub(crate) fn toggle_log(&mut self, start: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane() else {
            return;
        };
        let dir = self.log_dir();
        let message = if start {
            pane.update(cx, |pane, cx| {
                let title = pane.title().to_owned();
                pane.start_log(&dir, &title, cx)
            })
            .map_or_else(
                |error| format!("{}: {error}", tr("Could not start logging")),
                |path| {
                    tr_with(
                        "Logging to {path}",
                        &[("path", &path.display().to_string())],
                    )
                },
            )
        } else {
            pane.update(cx, |pane, _| pane.stop_log()).map_or_else(
                || tr("Not logging").to_owned(),
                |(path, error)| log_stopped(&path, error.as_deref()),
            )
        };
        self.extra_notice(&message, window, cx);
    }

    /// The notice for a log that a disk error stopped.
    #[cfg(feature = "save-output")]
    pub(crate) fn log_failed(
        &mut self,
        path: &std::path::Path,
        error: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.extra_notice(&log_stopped(path, Some(error)), window, cx);
    }

    /// Runs `docker ps` off the UI thread, then offers the running containers.
    #[cfg(feature = "docker")]
    fn list_containers(window: &mut Window, cx: &mut Context<Self>) {
        let job = cx.background_executor().spawn(async move {
            std::process::Command::new("docker")
                .args(dt_mod_docker::PS_ARGS)
                .stdin(std::process::Stdio::null())
                .output()
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let containers = match result {
                    Ok(output) if output.status.success() => {
                        dt_mod_docker::parse_ps(&String::from_utf8_lossy(&output.stdout))
                    }
                    Ok(output) => {
                        let reason = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                        this.extra_notice(&format!("{}: {reason}", tr("Docker error")), window, cx);
                        return;
                    }
                    Err(error) => {
                        this.extra_notice(
                            &format!("{}: {error}", tr("Docker is not available")),
                            window,
                            cx,
                        );
                        return;
                    }
                };
                if containers.is_empty() {
                    this.extra_notice(tr("No running containers."), window, cx);
                    return;
                }
                let items = containers
                    .into_iter()
                    .map(|container| PaletteItem {
                        id: container.id,
                        title: container.name,
                        detail: Some(container.image),
                    })
                    .collect();
                this.open_overlay(PaletteKind::DockerPick, items, String::new(), window, cx);
            });
        })
        .detach();
    }

    /// Opens a tab with a shell in the container.
    #[cfg(feature = "docker")]
    pub(crate) fn open_container(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let options = crate::pane::PaneOptions {
            command: Some(dt_pty::CommandSpec::new(
                "docker",
                dt_mod_docker::exec_args(id),
            )),
            ..crate::pane::PaneOptions::default()
        };
        self.open_tab(options, window, cx);
    }

    /// Title rules from `[module_settings.title-control]` while the module is on.
    #[cfg_attr(not(feature = "title-control"), allow(clippy::unused_self))]
    pub(crate) fn title_rules(&self) -> crate::tab_bar::TitleRules {
        #[cfg(feature = "title-control")]
        {
            if !self.module_enabled("title-control") {
                return None;
            }
            let table = self.config.module_settings.get("title-control");
            let list = |key: &str| -> Vec<String> {
                table
                    .and_then(|table| table.get(key))
                    .and_then(toml::Value::as_array)
                    .map_or_else(Vec::new, |items| {
                        items
                            .iter()
                            .filter_map(toml::Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
            };
            let max_length = table
                .and_then(|table| table.get("max_length"))
                .and_then(toml::Value::as_integer)
                .and_then(|value| usize::try_from(value).ok())
                .unwrap_or(0);
            Some(dt_mod_title_control::Rules {
                remove_prefix: list("remove_prefix"),
                remove_suffix: list("remove_suffix"),
                max_length,
            })
        }
        #[cfg(not(feature = "title-control"))]
        {
            None
        }
    }

    /// Compiles `[[module_settings.highlight.rules]]` while the module is on.
    #[cfg_attr(not(feature = "highlight"), allow(clippy::unused_self))]
    pub(crate) fn build_highlighter(&self) -> Option<dt_render::Highlighter> {
        #[cfg(feature = "highlight")]
        {
            if !self.module_enabled("highlight") {
                return None;
            }
            let rules = self
                .config
                .module_settings
                .get("highlight")?
                .get("rules")?
                .as_array()?;
            let specs: Vec<dt_mod_highlight::RuleSpec> = rules
                .iter()
                .filter_map(toml::Value::as_table)
                .map(|rule| {
                    let text = |key: &str| {
                        rule.get(key)
                            .and_then(toml::Value::as_str)
                            .map(str::to_owned)
                    };
                    let flag = |key: &str| {
                        rule.get(key)
                            .and_then(toml::Value::as_bool)
                            .unwrap_or(false)
                    };
                    dt_mod_highlight::RuleSpec {
                        text: text("text").unwrap_or_default(),
                        regex: flag("regex"),
                        case_sensitive: flag("case_sensitive"),
                        color: text("color").unwrap_or_default(),
                        background: text("background"),
                    }
                })
                .collect();
            let (highlighter, skipped) = dt_mod_highlight::Highlighter::new(&specs);
            if !skipped.is_empty() {
                tracing::warn!(?skipped, "highlight rules skipped: bad pattern or color");
            }
            if highlighter.is_empty() {
                return None;
            }
            let shared = std::sync::Arc::new(highlighter);
            Some(std::sync::Arc::new(move |line: &str| shared.ranges(line)))
        }
        #[cfg(not(feature = "highlight"))]
        {
            None
        }
    }

    /// Where saved workspaces live.
    #[cfg(feature = "workspaces")]
    fn workspaces_dir() -> std::path::PathBuf {
        dt_config::data_dir().join("workspaces")
    }

    /// Saves the open tabs under `name`, in the session file format.
    #[cfg(feature = "workspaces")]
    pub(crate) fn save_workspace(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = Self::workspaces_dir();
        let Some(path) = dt_mod_workspaces::file_for(&dir, name) else {
            return;
        };
        let snapshot = self.session_snapshot(cx);
        let result = std::fs::create_dir_all(&dir)
            .map_err(|error| error.to_string())
            .and_then(|()| snapshot.save(&path).map_err(|error| error.to_string()));
        let message = match result {
            Ok(()) => format!("{} \"{}\"", tr("Workspace saved:"), name.trim()),
            Err(error) => format!("{}: {error}", tr("Could not save the workspace")),
        };
        self.extra_notice(&message, window, cx);
    }

    #[cfg(feature = "workspaces")]
    fn pick_workspace(&mut self, kind: PaletteKind, window: &mut Window, cx: &mut Context<Self>) {
        let saved = dt_mod_workspaces::list(&Self::workspaces_dir());
        if saved.is_empty() {
            self.extra_notice(tr("No saved workspaces."), window, cx);
            return;
        }
        let items = saved
            .into_iter()
            .map(|(name, path)| PaletteItem {
                id: path.to_string_lossy().into_owned(),
                title: name,
                detail: None,
            })
            .collect();
        self.open_overlay(kind, items, String::new(), window, cx);
    }

    /// Opens a saved workspace's tabs next to the open ones.
    #[cfg(feature = "workspaces")]
    pub(crate) fn open_workspace(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snapshot = dt_ui::session::SessionSnapshot::load(std::path::Path::new(path));
        for state in snapshot.tabs {
            self.add_stored_tab(state, window, cx);
        }
        self.after_change(window, cx);
    }

    /// Plans an import of Tabby's configuration and shows what it would change.
    #[cfg(feature = "tabby-import")]
    pub(crate) fn preview_tabby_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = crate::import::candidates()
            .into_iter()
            .find(|path| path.is_file())
        else {
            self.extra_notice(tr("No Tabby configuration found."), window, cx);
            return;
        };
        let text = match std::fs::read_to_string(&source) {
            Ok(text) => text,
            Err(error) => {
                self.extra_notice(&format!("{}: {error}", source.display()), window, cx);
                return;
            }
        };
        let plan = match dt_mod_tabby_import::plan_import(&text, &self.config) {
            Ok(plan) => plan,
            Err(error) => {
                self.extra_notice(&import_error_text(&error), window, cx);
                return;
            }
        };
        let mut items = vec![
            PaletteItem {
                id: "apply".to_owned(),
                title: tr("Import").to_owned(),
                detail: Some(source.display().to_string()),
            },
            PaletteItem {
                id: String::new(),
                title: tr("Cancel").to_owned(),
                detail: None,
            },
        ];
        let report = &plan.report;
        for (label, lines) in [
            (tr("Imported"), &report.imported),
            (tr("Adapted"), &report.adapted),
            (tr("Skipped"), &report.skipped),
        ] {
            items.extend(lines.iter().map(|line| PaletteItem {
                id: "info".to_owned(),
                title: line.clone(),
                detail: Some(label.to_owned()),
            }));
        }
        if plan.vault.is_some() {
            items.push(PaletteItem {
                id: "info".to_owned(),
                title: tr("Tabby's vault: run duskterm --import-tabby --apply --vault to move its secrets").to_owned(),
                detail: None,
            });
        }
        self.tabby_plan = Some(Box::new(plan));
        self.open_overlay(PaletteKind::TabbyImport, items, String::new(), window, cx);
    }

    /// Applies the previewed import: a backup of the config, the new config, then its secrets.
    #[cfg(feature = "tabby-import")]
    pub(crate) fn apply_tabby_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.tabby_plan.take() else {
            return;
        };
        if let Some(store) = &self.store
            && let Err(error) = crate::import::backup_config(&store.path())
        {
            self.extra_notice(
                &format!("{}: {error}", tr("Could not back up the config")),
                window,
                cx,
            );
            return;
        }
        let plan = *plan;
        #[cfg(feature = "ssh")]
        crate::import::trust_known_hosts(&plan.known_hosts);
        self.commit_config(plan.config, cx);
        for secret in &plan.report.secrets {
            self.store_secret(
                secret.key().to_owned(),
                zeroize::Zeroizing::new(secret.value().to_owned()),
                window,
                cx,
            );
        }
        self.extra_notice(
            tr("Import complete. SSH passwords Tabby kept in the keychain: run duskterm --import-tabby --apply to copy them."),
            window,
            cx,
        );
    }
}

/// An import failure in the interface language. Detail from the file stays as it is.
#[cfg(feature = "tabby-import")]
fn import_error_text(error: &dt_mod_tabby_import::ImportError) -> String {
    use dt_core::i18n::tr_with;
    use dt_mod_tabby_import::ImportError;
    match error {
        ImportError::VaultDecrypt => {
            tr("Wrong vault passphrase, or the vault is damaged").to_owned()
        }
        ImportError::VaultVersion(version) => tr_with(
            "Unsupported Tabby vault version {version}",
            &[("version", &version.to_string())],
        ),
        ImportError::VaultFormat(detail) => tr_with(
            "The Tabby vault is damaged: {detail}",
            &[("detail", detail)],
        ),
        ImportError::Config(detail) => tr_with(
            "The Tabby configuration cannot be read: {detail}",
            &[("detail", detail)],
        ),
    }
}

/// The notice for a closed log: where it is, or why it is incomplete.
#[cfg(feature = "save-output")]
fn log_stopped(path: &std::path::Path, error: Option<&str>) -> String {
    let path = path.display().to_string();
    match error {
        None => tr_with("Log saved to {path}", &[("path", &path)]),
        Some(error) => tr_with(
            "Logging stopped: {error} ({path})",
            &[("error", error), ("path", &path)],
        ),
    }
}
