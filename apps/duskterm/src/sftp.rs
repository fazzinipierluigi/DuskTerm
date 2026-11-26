//! The SFTP panel in the workspace: opening it on an SSH tab, file dialogs and transfers.

use crate::palette::{PaletteItem, PaletteKind};
use crate::pane::TerminalPane;
use crate::sftp_format;
use crate::sftp_panel::{SftpEvent, SftpPanel, SharedClient, connect};
use crate::workspace::Workspace;
use dt_core::i18n::{tr, tr_with};
use dt_mod_sftp::Transfer;
use gpui::{AppContext as _, Context, Entity, PathPromptOptions, Subscription, WeakEntity, Window};
use std::path::PathBuf;
use std::sync::Arc;

/// An SFTP failure in the interface language. Detail from the system or the server stays as it is.
pub(crate) fn error_text(error: &dt_mod_sftp::SftpError) -> String {
    use dt_mod_sftp::SftpError;
    match error {
        SftpError::Ssh(error) => crate::ssh::error_text(error),
        SftpError::Protocol(detail) => tr_with("SFTP failed: {detail}", &[("detail", detail)]),
        SftpError::Io(error) => tr_with("File error: {detail}", &[("detail", &error.to_string())]),
        SftpError::Exists(path) => tr_with(
            "{name} already exists",
            &[("name", &path.display().to_string())],
        ),
        SftpError::RemoteExists(name) => {
            tr_with("{name} already exists on the server", &[("name", name)])
        }
        SftpError::UnsafeName => tr("The file name is not safe").to_owned(),
        SftpError::Cancelled => tr("The transfer was cancelled").to_owned(),
        SftpError::NoSudo => tr("The server has no sudo").to_owned(),
        SftpError::NoSftpServer => tr("The server has no sftp-server program").to_owned(),
        SftpError::SudoRefused => tr("sudo refused the password").to_owned(),
    }
}

/// The open SFTP panel and the pane it belongs to.
pub(crate) struct OpenPanel {
    pub(crate) panel: Entity<SftpPanel>,
    pub(crate) pane: WeakEntity<TerminalPane>,
    _events: Subscription,
}

/// One upload or download, listed under the transfers button.
pub(crate) struct TransferItem {
    pub(crate) name: String,
    pub(crate) transfer: Arc<Transfer>,
    pub(crate) outcome: Option<Result<(), String>>,
}

impl TransferItem {
    /// Progress text for the transfers list.
    pub(crate) fn state(&self) -> String {
        match &self.outcome {
            Some(Ok(())) => tr("Done").to_owned(),
            Some(Err(error)) => tr_with("Failed: {error}", &[("error", error)]),
            None => {
                let (done, total) = self.transfer.progress();
                done.saturating_mul(100).checked_div(total).map_or_else(
                    || tr("Starting").to_owned(),
                    |percent| format!("{percent}%"),
                )
            }
        }
    }
}

/// A remote file open in an editor. Dropping it stops the upload on save and deletes the copy.
pub(crate) struct EditCopy {
    dir: PathBuf,
    _watcher: notify::RecommendedWatcher,
}

impl Drop for EditCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What a pending SFTP prompt is about.
#[derive(Clone)]
pub(crate) enum SftpPrompt {
    Delete(String),
    Menu(Option<(String, bool)>),
}

/// Test hook: file dialogs need a desktop portal, which the test container has not.
/// `DUSKTERM_TEST_PICK=<dir>` answers save dialogs with `<dir>/<name>`, file pickers with the
/// files in `<dir>/up`, and folder pickers with `<dir>/folder` (or `<dir>` for downloads).
fn test_pick() -> Option<PathBuf> {
    crate::test_hooks::var("DUSKTERM_TEST_PICK").map(PathBuf::from)
}

impl Workspace {
    /// Opens the SFTP panel on the active SSH tab, at the shell's directory when it reports one.
    pub(crate) fn open_sftp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane() else {
            return;
        };
        if let Some(open) = &self.sftp
            && open.pane == pane.downgrade()
        {
            window.focus(&open.panel.read(cx).focus_handle());
            return;
        }
        let Some(session) = pane.read(cx).ssh_session() else {
            return;
        };
        let path = pane
            .read(cx)
            .cwd()
            .filter(|path| path.starts_with('/'))
            .unwrap_or("/")
            .to_owned();
        let theme = self.theme;
        let panel = cx.new(|cx| SftpPanel::new(path, theme, cx));
        let events = cx.subscribe_in(&panel, window, Self::on_sftp_event);
        window.focus(&panel.read(cx).focus_handle());
        self.sftp = Some(OpenPanel {
            panel: panel.clone(),
            pane: pane.downgrade(),
            _events: events,
        });
        let weak = panel.downgrade();
        cx.spawn(async move |_, cx| {
            let client = cx
                .background_executor()
                .spawn(async move { connect(&session) })
                .await;
            let _ = weak.update(cx, |panel, cx| panel.connected(client, cx));
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn close_sftp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sftp = None;
        // Local copies and their watchers end with the panel.
        self.edits.clear();
        self.after_change(window, cx);
    }

    fn sftp_panel(&self) -> Option<Entity<SftpPanel>> {
        self.sftp.as_ref().map(|open| open.panel.clone())
    }

    /// Runs an SFTP palette command on the open panel.
    pub(crate) fn run_sftp_action(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if id == "open-sftp" {
            return self.open_sftp(window, cx);
        }
        let Some(panel) = self.sftp_panel() else {
            return;
        };
        match id {
            "sftp-refresh" => panel.update(cx, SftpPanel::refresh),
            "sftp-upload-files" => self.upload(false, window, cx),
            "sftp-upload-folder" => self.upload(true, window, cx),
            "sftp-create-directory" => self.ask_directory_name(window, cx),
            "sftp-elevate" => self.elevate_sftp(window, cx),
            "sftp-edit" => {
                if let Some((path, false)) = panel.read(cx).selected_entry() {
                    self.edit_remote(path, window, cx);
                }
            }
            _ => {}
        }
    }

    fn on_sftp_event(
        &mut self,
        _: &Entity<SftpPanel>,
        event: &SftpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SftpEvent::Close => self.close_sftp(window, cx),
            SftpEvent::Download { path, is_dir } => {
                self.download(path.clone(), *is_dir, window, cx);
            }
            SftpEvent::Delete { path } => self.on_sftp_event_delete(path.clone(), window, cx),
            SftpEvent::Menu { entry } => {
                // Tabby's context menu: Create directory, then Download or Download directory,
                // then Delete.
                self.sftp_prompt = Some(SftpPrompt::Menu(entry.clone()));
                let mut items = vec![PaletteItem {
                    id: "mkdir".to_owned(),
                    title: tr("Create directory").to_owned(),
                    detail: None,
                }];
                if let Some((_, false)) = entry {
                    items.push(PaletteItem {
                        id: "edit".to_owned(),
                        title: "Edit".to_owned(),
                        detail: None,
                    });
                }
                if let Some((_, is_dir)) = entry {
                    let title = if *is_dir {
                        "Download directory"
                    } else {
                        "Download"
                    };
                    items.push(PaletteItem {
                        id: "download".to_owned(),
                        title: title.to_owned(),
                        detail: None,
                    });
                    items.push(PaletteItem {
                        id: "delete".to_owned(),
                        title: "Delete".to_owned(),
                        detail: None,
                    });
                }
                self.open_overlay(PaletteKind::SftpChoice, items, String::new(), window, cx);
            }
            SftpEvent::CreateDirectory => self.ask_directory_name(window, cx),
            SftpEvent::UploadFiles => self.upload(false, window, cx),
            SftpEvent::UploadFolder => self.upload(true, window, cx),
            SftpEvent::Elevate => self.elevate_sftp(window, cx),
        }
    }

    fn ask_directory_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sftp.is_some() {
            self.open_overlay(
                PaletteKind::SftpNewDirectory,
                Vec::new(),
                String::new(),
                window,
                cx,
            );
        }
    }

    /// A choice in the delete confirmation or the context menu.
    pub(crate) fn on_sftp_choice(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match (self.sftp_prompt.take(), id) {
            (Some(SftpPrompt::Delete(path)), "delete") => self.delete_remote(path, window, cx),
            // The menu's Delete still asks first, as Tabby.
            (Some(SftpPrompt::Menu(Some((path, _)))), "delete") => {
                self.on_sftp_event_delete(path, window, cx);
            }
            (Some(SftpPrompt::Menu(Some((path, is_dir)))), "download") => {
                self.download(path, is_dir, window, cx);
            }
            (Some(SftpPrompt::Menu(_)), "mkdir") => self.ask_directory_name(window, cx),
            (Some(SftpPrompt::Menu(Some((path, false)))), "edit") => {
                self.edit_remote(path, window, cx);
            }
            _ => {}
        }
    }

    fn on_sftp_event_delete(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        // Cancel comes first, so a stray Enter never deletes.
        let items = vec![
            PaletteItem {
                id: "cancel".to_owned(),
                title: "Cancel".to_owned(),
                detail: Some(format!("Delete {path}?")),
            },
            PaletteItem {
                id: "delete".to_owned(),
                title: "Delete".to_owned(),
                detail: None,
            },
        ];
        self.sftp_prompt = Some(SftpPrompt::Delete(path));
        self.open_overlay(PaletteKind::SftpChoice, items, String::new(), window, cx);
    }

    fn delete_remote(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.sftp_panel().and_then(|panel| panel.read(cx).client()) else {
            return;
        };
        Self::run_on_client(
            client,
            move |client| client.remove(&path).map_err(|e| error_text(&e)),
            window,
            cx,
        );
    }

    pub(crate) fn on_sftp_directory_name(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = name.trim();
        let Some(panel) = self.sftp_panel() else {
            return;
        };
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            return;
        }
        let Some(client) = panel.read(cx).client() else {
            return;
        };
        let path = sftp_format::join(&panel.read(cx).path, name);
        Self::run_on_client(
            client,
            move |client| client.create_dir(&path).map_err(|e| error_text(&e)),
            window,
            cx,
        );
    }

    /// Runs a short operation off the UI thread, then refreshes the listing.
    fn run_on_client(
        client: SharedClient,
        operation: impl FnOnce(&dt_mod_sftp::SftpClient) -> Result<(), String> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let client = client
                        .lock()
                        .map_err(|_| tr("The SFTP client failed").to_owned())?;
                    operation(&client)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(panel) = this.sftp_panel() {
                    panel.update(cx, |panel, cx| match result {
                        Ok(()) => panel.refresh(cx),
                        Err(error) => panel.show_error(&error, cx),
                    });
                }
            });
        })
        .detach();
    }

    fn download(
        &mut self,
        path: String,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.sftp_panel().and_then(|panel| panel.read(cx).client()) else {
            return;
        };
        let name = path.rsplit('/').next().unwrap_or("download").to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let target = if let Some(pick) = test_pick() {
                Some(if is_dir { pick } else { pick.join(&name) })
            } else if is_dir {
                let picked = cx.update(|_, cx| {
                    cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some(tr("Download here").into()),
                    })
                });
                match picked {
                    Ok(receiver) => receiver
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .flatten()
                        .and_then(|paths| paths.into_iter().next()),
                    Err(_) => None,
                }
            } else {
                let home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
                let picked = cx.update(|_, cx| cx.prompt_for_new_path(&home, Some(&name)));
                match picked {
                    Ok(receiver) => receiver.await.ok().and_then(Result::ok).flatten(),
                    Err(_) => None,
                }
            };
            let Some(target) = target else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.start_transfer(name.clone(), client, cx, move |client, transfer| {
                    if is_dir {
                        client.download_dir(&path, &target, transfer).map(|_| ())
                    } else {
                        client.download_as(&path, &target, transfer).map(|_| ())
                    }
                    .map_err(|error| error_text(&error))
                });
            });
        })
        .detach();
    }

    fn upload(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.sftp_panel() else {
            return;
        };
        let Some(client) = panel.read(cx).client() else {
            return;
        };
        let remote = panel.read(cx).path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let picked: Option<Vec<PathBuf>> = if let Some(pick) = test_pick() {
                if folder {
                    Some(vec![pick.join("folder")])
                } else {
                    std::fs::read_dir(pick.join("up")).ok().map(|entries| {
                        entries
                            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                            .collect()
                    })
                }
            } else {
                let picked = cx.update(|_, cx| {
                    cx.prompt_for_paths(PathPromptOptions {
                        files: !folder,
                        directories: folder,
                        multiple: !folder,
                        prompt: Some("Upload".into()),
                    })
                });
                match picked {
                    Ok(receiver) => receiver.await.ok().and_then(Result::ok).flatten(),
                    Err(_) => None,
                }
            };
            let Some(paths) = picked else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                for local in paths {
                    let name = local.file_name().map_or_else(
                        || "upload".to_owned(),
                        |name| name.to_string_lossy().into_owned(),
                    );
                    let remote = remote.clone();
                    this.start_transfer(name, client.clone(), cx, move |client, transfer| {
                        if folder {
                            client.upload_dir(&local, &remote, transfer)
                        } else {
                            client.upload_with(&local, &remote, transfer)
                        }
                        .map_err(|error| error_text(&error))
                    });
                }
            });
        })
        .detach();
    }

    /// Runs a transfer off the UI thread and lists it under the transfers button.
    fn start_transfer(
        &mut self,
        name: String,
        client: SharedClient,
        cx: &mut Context<Self>,
        work: impl FnOnce(&dt_mod_sftp::SftpClient, &Transfer) -> Result<(), String> + Send + 'static,
    ) {
        let transfer = Arc::new(Transfer::default());
        self.transfers.push(TransferItem {
            name,
            transfer: transfer.clone(),
            outcome: None,
        });
        let index = self.transfers.len() - 1;
        let watched = transfer.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let client = client
                        .lock()
                        .map_err(|_| tr("The SFTP client failed").to_owned())?;
                    work(&client, &watched)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(item) = this.transfers.get_mut(index) {
                    item.outcome = Some(result);
                }
                if let Some(panel) = this.sftp_panel() {
                    panel.update(cx, SftpPanel::refresh);
                }
                cx.notify();
            });
        })
        .detach();
        // Progress redraws while the transfer runs.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let running = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        this.transfers.iter().any(|item| item.outcome.is_none())
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Edits a remote file: a private copy opens in the user's editor, and each save that changes
    /// it is uploaded back with [`dt_mod_sftp::SftpClient::replace`].
    pub(crate) fn edit_remote(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.sftp_panel() else {
            return;
        };
        let Some(client) = panel.read(cx).client() else {
            return;
        };
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let dir = match crate::sftp_edit::private_dir(runtime) {
            Ok(dir) => dir,
            Err(error) => return self.sftp_error(&error.to_string(), cx),
        };
        let name = path.rsplit('/').next().unwrap_or("file").to_owned();
        let local = dir.join(&name);
        cx.spawn_in(window, async move |this, cx| {
            let fetched = {
                let (client, path, local) = (client.clone(), path.clone(), local.clone());
                cx.background_executor()
                    .spawn(async move {
                        let client = client
                            .lock()
                            .map_err(|_| tr("The SFTP client failed").to_owned())?;
                        client
                            .download_as(&path, &local, &Transfer::default())
                            .map_err(|error| error_text(&error))?;
                        std::fs::read(&local).map_err(|error| error.to_string())
                    })
                    .await
            };
            let _ = this.update_in(cx, |this, window, cx| match fetched {
                Ok(content) => this.watch_edit(path, &local, dir, &content, client, window, cx),
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&dir);
                    this.sftp_error(&error, cx);
                }
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments, reason = "one edited file")]
    fn watch_edit(
        &mut self,
        remote: String,
        local: &std::path::Path,
        dir: PathBuf,
        content: &[u8],
        client: SharedClient,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use futures::StreamExt as _;
        use notify::Watcher as _;
        let mut saved = crate::sftp_edit::Saved::default();
        saved.changed(content);
        let (changed, mut events) = futures::channel::mpsc::unbounded::<()>();
        let name = local.file_name().map(std::ffi::OsStr::to_os_string);
        let watcher =
            crate::file_watch::writes_only(move |event: notify::Result<notify::Event>| {
                if let Ok(event) = event
                    && event
                        .paths
                        .iter()
                        .any(|file| file.file_name() == name.as_deref())
                {
                    let _ = changed.unbounded_send(());
                }
            });
        let mut watcher = match watcher {
            Ok(watcher) => watcher,
            Err(error) => return self.sftp_error(&error.to_string(), cx),
        };
        if let Err(error) = watcher.watch(&dir, notify::RecursiveMode::NonRecursive) {
            return self.sftp_error(&error.to_string(), cx);
        }
        self.edits.push(EditCopy {
            dir,
            _watcher: watcher,
        });
        let copy_path = local.to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            while events.next().await.is_some() {
                // Editors write in several steps: wait for them to settle.
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
                while events.try_recv().is_ok() {}
                let Ok(content) = std::fs::read(&copy_path) else {
                    continue;
                };
                if !saved.changed(&content) {
                    continue;
                }
                let (client, remote, copy_path) =
                    (client.clone(), remote.clone(), copy_path.clone());
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let client = client
                            .lock()
                            .map_err(|_| tr("The SFTP client failed").to_owned())?;
                        client
                            .replace(&copy_path, &remote, &Transfer::default())
                            .map_err(|error| error_text(&error))
                    })
                    .await;
                let alive = this.update(cx, |this, cx| {
                    if let Some(panel) = this.sftp_panel() {
                        panel.update(cx, |panel, cx| match &result {
                            Ok(()) => panel.refresh(cx),
                            Err(error) => panel.show_error(error, cx),
                        });
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        self.open_in_editor(local, window, cx);
    }

    /// Opens a local copy in `$VISUAL` or `$EDITOR` in a new tab, else in the desktop's default
    /// application.
    fn open_in_editor(
        &mut self,
        local: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = crate::sftp_edit::editor(|name| std::env::var(name).ok());
        match editor {
            crate::sftp_edit::Editor::Terminal(mut words) => {
                let program = words.remove(0);
                words.push(local.display().to_string());
                let options = crate::pane::PaneOptions {
                    command: Some(dt_pty::CommandSpec::new(program, words)),
                    ..crate::pane::PaneOptions::default()
                };
                self.open_tab(options, window, cx);
            }
            crate::sftp_edit::Editor::Desktop => {
                let (program, args): (&str, Vec<&std::ffi::OsStr>) = if cfg!(target_os = "macos") {
                    ("open", vec![local.as_os_str()])
                } else if cfg!(windows) {
                    ("explorer", vec![local.as_os_str()])
                } else {
                    ("xdg-open", vec![local.as_os_str()])
                };
                if let Err(error) = std::process::Command::new(program).args(args).spawn() {
                    self.sftp_error(
                        &tr_with(
                            "Could not open an editor: {error}",
                            &[("error", &error.to_string())],
                        ),
                        cx,
                    );
                }
            }
        }
    }

    /// Reopens SFTP as root through `sudo`. The saved login password is tried first, as it is
    /// usually the sudo password too, then the password is asked.
    pub(crate) fn elevate_sftp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.sftp else {
            return;
        };
        if open.panel.read(cx).is_root() {
            return;
        }
        let Some(pane) = open.pane.upgrade() else {
            return;
        };
        let Some(session) = pane.read(cx).ssh_session() else {
            return;
        };
        let target = pane.read(cx).profile_id().and_then(|id| {
            self.profiles()
                .into_iter()
                .find(|profile| profile.id == id)
                .and_then(|profile| crate::ssh::pending_target(&profile))
        });
        cx.spawn_in(window, async move |this, cx| {
            let checked = {
                let session = session.clone();
                cx.background_executor()
                    .spawn(async move { dt_mod_sftp::sudo_check(&session) })
                    .await
            };
            let _ = this.update_in(cx, |this, window, cx| match checked {
                Err(error) => this.sftp_error(&error_text(&error), cx),
                Ok(dt_mod_sftp::SudoNeeds::Nothing) => {
                    Self::try_sudo(session, None, false, window, cx);
                }
                Ok(dt_mod_sftp::SudoNeeds::Password) => match target {
                    Some(target) => this.load_password(
                        target,
                        window,
                        cx,
                        Box::new(move |this, saved, window, cx| match saved {
                            Some(saved) => Self::try_sudo(session, Some(saved), true, window, cx),
                            None => this.ask_sudo_password(session, window, cx),
                        }),
                    ),
                    None => this.ask_sudo_password(session, window, cx),
                },
            });
        })
        .detach();
    }

    fn ask_sudo_password(
        &mut self,
        session: Arc<dt_mod_ssh::SshSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sudo_session = Some(session);
        self.open_overlay(
            PaletteKind::SudoPassword,
            Vec::new(),
            String::new(),
            window,
            cx,
        );
    }

    /// The password typed for `sudo`.
    pub(crate) fn on_sudo_password(
        &mut self,
        password: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sudo_session.take() {
            let password = zeroize::Zeroizing::new(password.to_owned());
            Self::try_sudo(session, Some(password), false, window, cx);
        }
    }

    /// Starts SFTP under `sudo`. A refused saved password falls back to asking.
    fn try_sudo(
        session: Arc<dt_mod_ssh::SshSession>,
        password: Option<zeroize::Zeroizing<String>>,
        saved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let elevated = {
                let session = session.clone();
                cx.background_executor()
                    .spawn(async move {
                        dt_mod_sftp::SftpClient::over_sudo(
                            &session,
                            password.as_deref().map(String::as_str),
                        )
                    })
                    .await
            };
            let _ = this.update_in(cx, |this, window, cx| match elevated {
                Ok(client) => {
                    if let Some(panel) = this.sftp_panel() {
                        let client = Arc::new(std::sync::Mutex::new(client));
                        panel.update(cx, |panel, cx| panel.elevated(client, cx));
                        window.focus(&panel.read(cx).focus_handle());
                    }
                }
                Err(dt_mod_sftp::SftpError::SudoRefused) if saved => {
                    this.ask_sudo_password(session, window, cx);
                }
                Err(error) => this.sftp_error(&error_text(&error), cx),
            });
        })
        .detach();
    }

    fn sftp_error(&self, error: &str, cx: &mut Context<Self>) {
        if let Some(panel) = self.sftp_panel() {
            panel.update(cx, |panel, cx| panel.show_error(error, cx));
        }
    }

    /// Lists transfers. Choosing a running one cancels it.
    pub(crate) fn open_transfers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self
            .transfers
            .iter()
            .enumerate()
            .rev()
            .map(|(index, item)| PaletteItem {
                id: index.to_string(),
                title: item.name.clone(),
                detail: Some(if item.outcome.is_none() {
                    tr_with("{state} (Enter cancels)", &[("state", &item.state())])
                } else {
                    item.state()
                }),
            })
            .collect();
        self.open_overlay(PaletteKind::Transfers, items, String::new(), window, cx);
    }

    pub(crate) fn on_transfer_chosen(&mut self, id: &str) {
        if let Some(item) = id
            .parse::<usize>()
            .ok()
            .and_then(|index| self.transfers.get(index))
            && item.outcome.is_none()
        {
            item.transfer.cancel();
        }
    }

    /// Overall progress of running transfers, for the transfers button.
    pub(crate) fn transfers_progress(&self) -> String {
        let (done, total) = self
            .transfers
            .iter()
            .filter(|item| item.outcome.is_none())
            .map(|item| item.transfer.progress())
            .fold((0, 0), |(done, total), (d, t)| (done + d, total + t));
        done.saturating_mul(100)
            .checked_div(total)
            .map_or_else(String::new, |percent| format!("{percent}%"))
    }

    /// Whether a transfer is running, which shows the transfers button.
    pub(crate) fn transfers_running(&self) -> bool {
        self.transfers.iter().any(|item| item.outcome.is_none())
    }
}
