//! The updater module in the app: the daily check at start, "Check for updates" from the
//! palette and the Application page, Tabby's update question, and the restart.
//!
//! Every check and download runs on GPUI's background executor, so the module costs no thread
//! of its own, and nothing here runs while the module is off.

use crate::message_box::DialogSpec;
use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;
use dt_core::i18n::{tr, tr_with};
use dt_mod_updater::{
    ApplyPlan, Artifact, CheckResult, Checked, ID, READ_TIMEOUT, UpdateError, VerifyingKey,
    Version, apply_update, check, cleanup_old, current_version, download_update, due, plan_for,
    recover_update, settings_from, trusted_keys,
};
use gpui::{Context, Window};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Only the first window of the process runs the start check and the cleanup.
static STARTED: AtomicBool = AtomicBool::new(false);
/// Only the first window of the process looks for an interrupted update.
static RECOVERED: AtomicBool = AtomicBool::new(false);

/// A check or a download in progress, and the flag that stops it. Nothing is allocated until
/// a check starts, so a window with the module off holds only these two empty fields.
#[derive(Default)]
pub(crate) struct UpdaterState {
    busy: bool,
    cancel: Option<Arc<AtomicBool>>,
}

impl UpdaterState {
    /// A fresh cancel flag for a new check or download: one set by an earlier turn-off never
    /// stops it.
    fn start(&mut self) -> Arc<AtomicBool> {
        self.busy = true;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        cancel
    }

    fn finish(&mut self) {
        self.busy = false;
        self.cancel = None;
    }
}

/// Unix seconds now.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The keys the feed may be signed with. The flows sign a local feed with a throwaway key,
/// passed as 64 hex characters; the hook exists only in `test-hooks` builds.
fn feed_keys() -> Result<Vec<VerifyingKey>, UpdateError> {
    if let Some(hex) = crate::test_hooks::var("DUSKTERM_TEST_UPDATER_KEY") {
        let hex = hex.to_string_lossy();
        let bytes: Option<Vec<u8>> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
            .collect();
        let bytes: [u8; 32] = bytes
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(UpdateError::Signature)?;
        return VerifyingKey::from_bytes(&bytes)
            .map(|key| vec![key])
            .map_err(|_| UpdateError::Signature);
    }
    trusted_keys()
}

/// The version this build reports. The flows stand in for a newer binary with the hook, since
/// they cannot build a second version of the app.
fn running_version() -> Version {
    crate::test_hooks::var("DUSKTERM_TEST_VERSION")
        .and_then(|text| text.to_str()?.parse().ok())
        .unwrap_or_else(current_version)
}

/// Records an updater event for the flows; nothing without the hook.
fn dump(line: &str) {
    if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_UPDATER_DUMP") {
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

/// The user's words for an update failure.
fn error_text(error: &UpdateError) -> String {
    match error {
        UpdateError::Signature => {
            tr("The update feed is not signed with DuskTerm's key").to_owned()
        }
        UpdateError::Manifest(detail) => tr_with(
            "The update feed is not valid: {detail}",
            &[("detail", detail)],
        ),
        UpdateError::Http(detail) => tr_with("Network error: {detail}", &[("detail", detail)]),
        UpdateError::Size | UpdateError::Checksum => {
            tr("The download does not match the update feed").to_owned()
        }
        UpdateError::Io(error) => error.to_string(),
        UpdateError::NotWritable => tr("The installed binary is not writable").to_owned(),
        UpdateError::PackageManaged => {
            tr("DuskTerm was installed by a package manager: update it there").to_owned()
        }
        UpdateError::Cancelled => tr("The update was cancelled").to_owned(),
        UpdateError::Busy => tr("Another DuskTerm is installing an update").to_owned(),
        UpdateError::Interrupted => tr(
            "An earlier update was interrupted and could not be undone yet; restart DuskTerm and try again",
        )
        .to_owned(),
        UpdateError::LeftAside(path) => tr_with(
            "The update failed and the binary was left at {path}; rename it back to start DuskTerm",
            &[("path", &path.display().to_string())],
        ),
    }
}

/// What the background check hands back: the result, the plan for an available update, and
/// the binary it was made for.
struct Found {
    checked: Checked,
    plan: Option<ApplyPlan>,
    exe: Option<PathBuf>,
}

/// The installed binary, resolved before anything replaces it.
fn installed_exe() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|exe| std::fs::canonicalize(&exe).unwrap_or(exe))
}

impl Workspace {
    /// Before the first tab opens: undoes an update that a crash cut short while it replaced
    /// the `ConPTY` bundle, so no tab starts with a mismatched `conpty.dll`/`OpenConsole.exe`.
    /// Nothing runs while the module is off.
    pub(crate) fn recover_updater(&self) {
        if !self.module_enabled(ID) || RECOVERED.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(exe) = installed_exe()
            && !recover_update(&exe)
        {
            // Logged by the module; updates refuse to start until a later start finishes it.
            tracing::debug!("an interrupted update is left for the next start");
        }
    }

    /// At start: removes what an earlier update left, then checks when the module is on, the
    /// feed URL is set, "Automatic Updates" is on and the last check is a day old.
    pub(crate) fn start_updater(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.module_enabled(ID) || STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        dump(&format!("started {}", running_version()));
        cx.background_executor()
            .spawn(async move {
                if let Some(exe) = installed_exe() {
                    cleanup_old(&exe);
                }
            })
            .detach();
        let settings = settings_from(self.config.module_settings.get(ID));
        if settings.check_on_start && !settings.url.is_empty() && due(settings.last_check, now()) {
            self.check_updates(false, window, cx);
        }
    }

    /// Fetches the feed off the UI thread. `manual` (the palette or the settings button) also
    /// reports "up to date" and errors; the start check only speaks when there is an update.
    pub(crate) fn check_updates(
        &mut self,
        manual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.module_enabled(ID) {
            return;
        }
        if self.updater.busy {
            if manual {
                self.update_notice(tr("Checking for updates…"), window, cx);
            }
            return;
        }
        let url = settings_from(self.config.module_settings.get(ID)).url;
        if url.is_empty() {
            if manual {
                self.update_notice(
                    tr("Set the update feed in Settings, Application, first"),
                    window,
                    cx,
                );
            }
            return;
        }
        let cancel = self.updater.start();
        let current = running_version();
        let job = cx.background_executor().spawn(async move {
            let keys = feed_keys()?;
            let checked = check(&url, current, &keys)?;
            let exe = checked.artifact.as_ref().and_then(|_| installed_exe());
            let plan = exe.as_deref().map(plan_for);
            Ok::<_, UpdateError>(Found { checked, plan, exe })
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updater.finish();
                // Turned off while the check ran: nothing more to say.
                if cancel.load(Ordering::Relaxed) || !this.module_enabled(ID) {
                    return;
                }
                this.after_check(result, manual, window, cx);
            });
        })
        .detach();
    }

    fn after_check(
        &mut self,
        result: Result<Found, UpdateError>,
        manual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = match result {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(%error, "update check failed");
                dump(&format!("error {error}"));
                if manual {
                    let text = format!(
                        "{}: {}",
                        tr("Could not check for updates"),
                        error_text(&error)
                    );
                    self.update_notice(&text, window, cx);
                }
                return;
            }
        };
        // A completed check counts for the daily schedule, whatever it found.
        let mut config = self.config.clone();
        crate::settings_model::set_module_value(
            &mut config,
            ID,
            "last_check",
            toml::Value::Integer(i64::try_from(now()).unwrap_or(i64::MAX)),
        );
        self.commit_config(config, cx);
        match (
            found.checked.result,
            found.checked.artifact,
            found.plan,
            found.exe,
        ) {
            (CheckResult::Available(version), Some(artifact), Some(plan), Some(exe)) => {
                dump(&format!("available {version}"));
                self.offer_update(version, artifact, plan, exe, window, cx);
            }
            (CheckResult::Disabled, ..) => {}
            _ => {
                dump("up to date");
                if manual {
                    self.update_notice(tr("DuskTerm is up to date"), window, cx);
                }
            }
        }
    }

    /// Tabby's question before installing, or where to download it when this binary cannot be
    /// replaced (a package manager owns it, or it is not writable).
    fn offer_update(
        &mut self,
        version: Version,
        artifact: Artifact,
        plan: ApplyPlan,
        exe: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let available = tr_with(
            "Version {version} is available",
            &[("version", &version.to_string())],
        );
        if let ApplyPlan::NotifyOnly(reason) = &plan {
            let text = format!(
                "{available}. {}. {}",
                error_text(reason),
                tr_with("Download it from {url}", &[("url", &artifact.url)])
            );
            dump("notify only");
            self.update_notice(&text, window, cx);
            return;
        }
        let message = format!(
            "{available}. {}",
            tr("Installing the update will close all tabs and restart DuskTerm.")
        );
        self.show_dialog(
            DialogSpec {
                message,
                buttons: &["Update", "Cancel"],
                default: 0,
                lines: Vec::new(),
                checks: Vec::new(),
                owner: Some(ID),
            },
            Box::new(move |this, choice, _, window, cx| {
                if choice == 0 {
                    this.install_update(version, artifact, plan, exe, window, cx);
                }
            }),
            window,
            cx,
        );
    }

    /// Downloads and verifies the update off the UI thread, replaces the binary (and the files
    /// installed beside it) and restarts.
    fn install_update(
        &mut self,
        version: Version,
        artifact: Artifact,
        plan: ApplyPlan,
        exe: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.updater.busy || !self.module_enabled(ID) {
            return;
        }
        let cancel = self.updater.start();
        self.update_notice(tr("Downloading the update…"), window, cx);
        let target = exe.clone();
        let job = cx.background_executor().spawn(async move {
            let dir = target
                .parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            let client = dt_http::Client::new();
            // The binary and its extra files (the ConPTY bundle on Windows), all verified
            // before any of them replaces a file of the install.
            let update = download_update(&client, &artifact, &dir, READ_TIMEOUT, &cancel)?;
            apply_update(plan, &target, update)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updater.finish();
                match result {
                    Ok(()) => {
                        dump(&format!("installed {version}"));
                        this.restart(&exe, version, window, cx);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "update failed");
                        dump(&format!("error {error}"));
                        let text = format!("{}: {}", tr("The update failed"), error_text(&error));
                        this.update_notice(&text, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Starts the updated binary with this process's arguments and quits. The session is saved
    /// and its lock released first, so the new process reopens the tabs.
    fn restart(
        &mut self,
        exe: &Path,
        version: Version,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hand_over_session(cx);
        let mut command = std::process::Command::new(exe);
        command.args(std::env::args_os().skip(1));
        crate::test_hooks::stand_in_version(&mut command, &version.to_string());
        match command.spawn() {
            Ok(_) => {
                dump("restarting");
                cx.quit();
            }
            Err(error) => {
                tracing::warn!(%error, "could not restart after the update");
                self.update_notice(
                    tr("The update is installed. Restart DuskTerm to use it."),
                    window,
                    cx,
                );
            }
        }
    }

    /// When the module is turned off: stops a check or download and takes back the update
    /// question. Cheap when there is nothing to stop.
    pub(crate) fn sync_updater(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.updater.cancel.is_none() && !self.dialogs.has(ID) {
            return;
        }
        if self.module_enabled(ID) {
            return;
        }
        if let Some(cancel) = self.updater.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.withdraw_dialogs(ID, window, cx);
    }

    fn update_notice(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        dump(&format!("notice {message}"));
        let items = vec![PaletteItem {
            id: String::new(),
            title: message.to_owned(),
            detail: None,
        }];
        self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::UpdaterState;

    #[test]
    fn idle_state_allocates_nothing() {
        let mut state = UpdaterState::default();
        assert!(!state.busy && state.cancel.is_none());
        // Each check gets a fresh flag: one set by a turn-off never stops the next.
        let first = state.start();
        first.store(true, std::sync::atomic::Ordering::Relaxed);
        state.finish();
        assert!(state.cancel.is_none());
        let second = state.start();
        assert!(!second.load(std::sync::atomic::Ordering::Relaxed));
    }
}
