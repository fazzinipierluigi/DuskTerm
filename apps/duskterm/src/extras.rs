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
            feature = "tmux",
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
            #[cfg(feature = "stats")]
            dt_mod_stats::TOGGLE => {
                self.toggle_stats(cx);
                true
            }
            #[cfg(feature = "tmux")]
            dt_mod_tmux::ATTACH => {
                self.list_tmux(window, cx);
                true
            }
            #[cfg(feature = "tmux")]
            dt_mod_tmux::CONTROL => {
                self.list_tmux_control(window, cx);
                true
            }
            #[cfg(feature = "tmux")]
            dt_mod_tmux::NEW => {
                self.ask_tmux_name(window, cx);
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
            #[cfg(feature = "updater")]
            dt_mod_updater::CHECK => {
                self.check_updates(true, window, cx);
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
                title: tr("Tabby's vault: its secrets can be moved after the import").to_owned(),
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
        let passwords = TabbyPasswords {
            vault: plan.vault.clone(),
            lookups: dt_mod_tabby_import::keychain_lookups(&plan.config),
            decrypted: None,
        };
        self.commit_config(plan.config, cx);
        for secret in &plan.report.secrets {
            self.store_secret(
                secret.key().to_owned(),
                zeroize::Zeroizing::new(secret.value().to_owned()),
                window,
                cx,
            );
        }
        self.tabby_passwords = Some(passwords);
        let step: crate::vault::VaultOp = Box::new(|this, _, window, cx| {
            this.show_tabby_passwords(Some(tr("Import complete").to_owned()), window, cx);
        });
        // A secret above may be waiting for the vault prompt: the passwords step comes after it.
        if self.overlay.is_some() {
            self.with_vault(step, window, cx);
        } else {
            step(self, false, window, cx);
        }
    }

    /// The passwords step of a Tabby import: its vault and its keychain entries, with `report`
    /// of the last step on top. With nothing left, only the report is shown.
    #[cfg(feature = "tabby-import")]
    pub(crate) fn show_tabby_passwords(
        &mut self,
        report: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut items: Vec<PaletteItem> = report
            .iter()
            .map(|report| PaletteItem {
                id: String::new(),
                title: report.clone(),
                detail: None,
            })
            .collect();
        if let Some(passwords) = &self.tabby_passwords {
            if passwords.vault.is_some() {
                items.push(PaletteItem {
                    id: "vault".to_owned(),
                    title: tr("Import the Tabby vault").to_owned(),
                    detail: Some(tr("Vault").to_owned()),
                });
            }
            if !passwords.lookups.is_empty() {
                items.push(PaletteItem {
                    id: "keychain".to_owned(),
                    title: tr("Import keychain passwords").to_owned(),
                    detail: None,
                });
            }
        }
        if items.len() == usize::from(report.is_some()) {
            self.tabby_passwords = None;
            if let Some(report) = report {
                self.extra_notice(&report, window, cx);
            }
            return;
        }
        // The report row comes first; the first action is selected below it.
        let selected = usize::from(report.is_some());
        items.push(PaletteItem {
            id: String::new(),
            title: tr("Close").to_owned(),
            detail: None,
        });
        self.open_overlay(
            PaletteKind::TabbyPasswords,
            items,
            String::new(),
            window,
            cx,
        );
        if let Some((palette, _)) = &self.overlay {
            palette.update(cx, |palette, _| palette.selected = selected);
        }
    }

    /// Asks for the passphrase of Tabby's vault once the `DuskTerm` vault is open: secrets are
    /// never read before they have somewhere to go.
    #[cfg(feature = "tabby-import")]
    pub(crate) fn ask_tabby_vault_passphrase(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_vault_or_setup(
            Box::new(|this, open, window, cx| {
                if open {
                    this.open_overlay(
                        PaletteKind::TabbyVaultPassphrase,
                        Vec::new(),
                        String::new(),
                        window,
                        cx,
                    );
                } else {
                    this.show_tabby_passwords(Some(tr("Vault is locked").to_owned()), window, cx);
                }
            }),
            window,
            cx,
        );
    }

    /// Reads Tabby's vault with `passphrase` off the UI thread, then moves its secrets into the
    /// `DuskTerm` vault. The passphrase is dropped as soon as the read ends, so it never waits on
    /// a second vault prompt; only the decrypted secrets wait, in [`TabbyPasswords`], and they
    /// are dropped when that prompt is cancelled or the step closes.
    #[cfg(feature = "tabby-import")]
    pub(crate) fn on_tabby_vault_passphrase(
        &mut self,
        passphrase: zeroize::Zeroizing<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(stored) = self
            .tabby_passwords
            .as_ref()
            .and_then(|passwords| passwords.vault.clone())
        else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let read = dt_mod_tabby_import::decrypt_vault(&stored, &passphrase);
                    drop(passphrase);
                    read
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match read {
                Err(error) => {
                    this.show_tabby_passwords(Some(import_error_text(&error)), window, cx);
                }
                Ok(secrets) => {
                    let Some(passwords) = &mut this.tabby_passwords else {
                        return;
                    };
                    passwords.decrypted = Some(secrets);
                    this.with_vault(Box::new(Self::store_tabby_vault), window, cx);
                }
            });
        })
        .detach();
    }

    /// Moves the decrypted Tabby secrets into the open vault, or drops them when it is locked.
    #[cfg(feature = "tabby-import")]
    fn store_tabby_vault(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(passwords) = self.tabby_passwords.as_mut() else {
            return;
        };
        let Some(secrets) = passwords.after_unlock(open) else {
            if !open {
                self.show_tabby_passwords(Some(tr("Vault is locked").to_owned()), window, cx);
            }
            return;
        };
        self.vault_in_background(
            move |vault| {
                let moved = dt_mod_tabby_import::move_secrets(&secrets, vault);
                drop(secrets);
                (moved, vault.save())
            },
            |this, result, window, cx| {
                let report = match result {
                    None => tr("Vault is locked").to_owned(),
                    Some((_, Err(error))) => {
                        format!("{}: {}", tr("Vault"), crate::vault::error_text(&error))
                    }
                    Some((moved, Ok(()))) => {
                        if let Some(passwords) = &mut this.tabby_passwords {
                            passwords.vault = None;
                        }
                        moved_text(moved)
                    }
                };
                this.show_tabby_passwords(Some(report), window, cx);
            },
            window,
            cx,
        );
    }

    /// Copies the SSH passwords Tabby kept in the system keychain: into the vault when one is
    /// set up, unlocked first, else into the app's own keychain entries. Tabby's stay as they are.
    /// A failure partway reports what was done before it.
    #[cfg(feature = "tabby-import")]
    pub(crate) fn import_tabby_keychain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lookups) = self
            .tabby_passwords
            .as_ref()
            .map(|passwords| passwords.lookups.clone())
        else {
            return;
        };
        if !self.vault.exists() {
            return Self::copy_tabby_keychain(lookups, window, cx);
        }
        self.with_vault(
            Box::new(move |this, open, window, cx| {
                if !open {
                    return this.show_tabby_passwords(
                        Some(tr("Vault is locked").to_owned()),
                        window,
                        cx,
                    );
                }
                cx.spawn_in(window, async move |this, cx| {
                    let read = crate::import_keychain::read_tabby_keychain(lookups, cx).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        let read_error = read.error;
                        let found = read.found;
                        this.vault_in_background(
                            move |vault| {
                                let moved = crate::import::store_keychain_passwords(&found, vault);
                                drop(found);
                                (moved, vault.save())
                            },
                            move |this, result, window, cx| {
                                let report = match result {
                                    None => tr("Vault is locked").to_owned(),
                                    Some((_, Err(error))) => format!(
                                        "{}: {}",
                                        tr("Vault"),
                                        crate::vault::error_text(&error)
                                    ),
                                    Some((moved, Ok(()))) => {
                                        let counts = moved_text(moved);
                                        match &read_error {
                                            None => {
                                                if let Some(passwords) = &mut this.tabby_passwords {
                                                    passwords.lookups.clear();
                                                }
                                                counts
                                            }
                                            Some(error) => {
                                                keychain_stopped(&counts, KeychainStep::Read, error)
                                            }
                                        }
                                    }
                                };
                                this.show_tabby_passwords(Some(report), window, cx);
                            },
                            window,
                            cx,
                        );
                    });
                })
                .detach();
            }),
            window,
            cx,
        );
    }

    /// Without a vault, Tabby's keychain passwords are copied to the app's keychain entries.
    #[cfg(feature = "tabby-import")]
    fn copy_tabby_keychain(
        lookups: Vec<dt_mod_tabby_import::KeychainLookup>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::import_keychain::{read_tabby_keychain, ssh_write, write_keychain};
        cx.spawn_in(window, async move |this, cx| {
            let read = read_tabby_keychain(lookups, cx).await;
            let writes = read
                .found
                .iter()
                .map(|(lookup, secret)| ssh_write(lookup, secret))
                .collect();
            drop(read.found);
            let progress = write_keychain(writes, cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let counts = stored_text(progress.stored, progress.kept);
                // A write failure stops the copy first; else a read failure stopped the read.
                let report = match (progress.error, read.error) {
                    (Some(error), _) => keychain_stopped(&counts, KeychainStep::Write, &error),
                    (None, Some(error)) => keychain_stopped(&counts, KeychainStep::Read, &error),
                    (None, None) => {
                        if let Some(passwords) = &mut this.tabby_passwords {
                            passwords.lookups.clear();
                        }
                        counts
                    }
                };
                this.show_tabby_passwords(Some(report), window, cx);
            });
        })
        .detach();
    }
}

/// What an applied Tabby import can still move. The vault section stays encrypted until the
/// user gives its passphrase; then only the decrypted secrets wait here, for the vault prompt.
#[cfg(feature = "tabby-import")]
pub(crate) struct TabbyPasswords {
    pub(crate) vault: Option<dt_mod_tabby_import::StoredVault>,
    pub(crate) lookups: Vec<dt_mod_tabby_import::KeychainLookup>,
    /// Tabby's secrets, read and waiting for the `DuskTerm` vault to open.
    pub(crate) decrypted: Option<dt_mod_tabby_import::TabbyVault>,
}

#[cfg(feature = "tabby-import")]
impl TabbyPasswords {
    /// After the vault prompt: the decrypted secrets to store when the vault opened. Nothing
    /// stays pending either way; a locked or cancelled vault drops them here.
    fn after_unlock(&mut self, open: bool) -> Option<dt_mod_tabby_import::TabbyVault> {
        let secrets = self.decrypted.take();
        if open { secrets } else { None }
    }
}

/// The report of a move into the vault.
#[cfg(feature = "tabby-import")]
fn moved_text(report: dt_mod_tabby_import::MoveReport) -> String {
    tr_with(
        "Secrets moved to the vault: {moved}. Already present and kept: {kept}",
        &[
            ("moved", &report.moved.to_string()),
            ("kept", &report.kept.to_string()),
        ],
    )
}

/// The report of a copy into the system keychain.
#[cfg(feature = "tabby-import")]
fn stored_text(stored: usize, kept: usize) -> String {
    tr_with(
        "Passwords stored in the system keychain: {stored}. Already present and kept: {kept}",
        &[("stored", &stored.to_string()), ("kept", &kept.to_string())],
    )
}

/// Which keychain operation failed.
#[cfg(feature = "tabby-import")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum KeychainStep {
    Read,
    Write,
}

/// The counts done before a keychain failure, then the failure. The system's message never holds
/// a secret.
#[cfg(feature = "tabby-import")]
fn keychain_stopped(counts: &str, step: KeychainStep, error: &anyhow::Error) -> String {
    let error = error.to_string();
    let failure = match step {
        KeychainStep::Read => tr_with(
            "Then the system keychain could not be read: {error}",
            &[("error", &error)],
        ),
        KeychainStep::Write => tr_with(
            "Then the system keychain could not be written: {error}",
            &[("error", &error)],
        ),
    };
    format!("{counts}. {failure}")
}

#[cfg(all(test, feature = "tabby-import"))]
mod tabby_password_tests {
    #![allow(clippy::unwrap_used)]
    use super::{KeychainStep, TabbyPasswords, keychain_stopped, stored_text};

    fn waiting() -> TabbyPasswords {
        let stored = crate::import::password_tests::stored();
        TabbyPasswords {
            decrypted: Some(
                dt_mod_tabby_import::decrypt_vault(
                    &stored,
                    crate::import::password_tests::TABBY_PHRASE,
                )
                .unwrap(),
            ),
            vault: Some(stored),
            lookups: Vec::new(),
        }
    }

    #[test]
    fn a_cancelled_unlock_leaves_nothing_pending() {
        let mut passwords = waiting();
        assert!(passwords.after_unlock(false).is_none());
        assert!(passwords.decrypted.is_none());
        // The vault row stays, so the user can try again with the passphrase.
        assert!(passwords.vault.is_some());
        assert!(passwords.after_unlock(true).is_none());
    }

    #[test]
    fn an_open_vault_takes_the_secrets_once() {
        let mut passwords = waiting();
        assert!(passwords.after_unlock(true).is_some());
        assert!(passwords.decrypted.is_none());
    }

    #[test]
    fn partial_keychain_copies_report_their_counts() {
        let counts = stored_text(2, 1);
        let write = keychain_stopped(&counts, KeychainStep::Write, &anyhow::anyhow!("locked"));
        assert_eq!(
            write,
            "Passwords stored in the system keychain: 2. Already present and kept: 1. \
             Then the system keychain could not be written: locked"
        );
        let read = keychain_stopped(&counts, KeychainStep::Read, &anyhow::anyhow!("gone"));
        assert!(read.ends_with("could not be read: gone"), "{read}");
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
