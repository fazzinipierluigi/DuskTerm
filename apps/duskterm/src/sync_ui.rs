//! Config sync through a private GitHub Gist: the settings it reads, and running the engine
//! off the UI thread. The token and the passphrase live in the vault or the keychain.

use crate::message_box::{MessageBox, MessageBoxEvent, Tone};
use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;
use dt_config::Config;
use dt_core::i18n::{tr, tr_with};
use dt_mod_sync_gist::diff::{DiffLine, line_diff};
use dt_mod_sync_gist::gist::{API, GistBackend};
use dt_mod_sync_gist::{
    Conflict, KdfCost, Resolution, SyncCrypto, SyncEngine, SyncError, SyncOutcome,
    describe_snapshot, restore_snapshot, snapshots_in,
};
use gpui::{AppContext as _, Context, SharedString, Window};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

/// Minutes between automatic syncs, as Tabby's "check for updates every minute" but lighter.
const PERIOD_SECS: u64 = 5 * 60;

/// Secret store entries.
pub(crate) const TOKEN_KEY: &str = "sync:github-token";
pub(crate) const PASSPHRASE_KEY: &str = "sync:passphrase";

fn table(config: &Config) -> Option<&toml::Table> {
    config.module_settings.get("sync")
}

/// The Gist id, empty until the first sync creates one.
pub(crate) fn gist_id(config: &Config) -> String {
    table(config)
        .and_then(|table| table.get("gist_id"))
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub(crate) fn flag(config: &Config, key: &str, default: bool) -> bool {
    table(config)
        .and_then(|table| table.get(key))
        .and_then(toml::Value::as_bool)
        .unwrap_or(default)
}

pub(crate) fn set_value(config: &mut Config, key: &str, value: toml::Value) {
    config
        .module_settings
        .entry("sync".to_owned())
        .or_default()
        .insert(key.to_owned(), value);
}

/// Sections left on this device, from Tabby's "Sync hotkeys" and "Sync window settings".
fn excluded(config: &Config) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if !flag(config, "hotkeys", true) {
        out.insert("hotkeys".to_owned());
    }
    if !flag(config, "settings", true) {
        out.insert("settings".to_owned());
    }
    out
}

/// A name for this device in the sync manifest. It never leaves the encrypted payload.
fn device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::fs::read_to_string("/etc/hostname").map(|name| name.trim().to_owned()))
        .unwrap_or_else(|_| "device".to_owned())
}

/// Where the engine keeps its state and snapshots.
fn sync_dir() -> std::path::PathBuf {
    dt_config::config_dir().join("sync")
}

/// What to do with the button chosen in a sync dialog.
type DialogDone = Box<dyn FnOnce(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)>;

/// The conflict dialog's lines: a legend, then each section's diff. "-" marks this device's
/// lines, "+" the remote ones.
fn conflict_lines(conflicts: &[Conflict]) -> Vec<(SharedString, Tone)> {
    let mut lines = vec![
        (format!("- {}", tr("Local")).into(), Tone::Removed),
        (format!("+ {}", tr("Remote")).into(), Tone::Added),
    ];
    for conflict in conflicts {
        lines.push((format!("[{}]", conflict.section).into(), Tone::Heading));
        let diff = line_diff(&conflict.local, &conflict.remote);
        // Unchanged lines far from any change fold into one "..." line.
        let mut near = vec![false; diff.len()];
        for (index, line) in diff.iter().enumerate() {
            if !matches!(line, DiffLine::Same(_)) {
                let end = (index + CONTEXT + 1).min(diff.len());
                near[index.saturating_sub(CONTEXT)..end].fill(true);
            }
        }
        let mut folded = false;
        for (line, near) in diff.into_iter().zip(near) {
            let (text, tone) = match line {
                DiffLine::Same(_) if !near => {
                    if !folded {
                        lines.push(("  ...".into(), Tone::Plain));
                    }
                    folded = true;
                    continue;
                }
                DiffLine::Same(text) => (format!("  {text}"), Tone::Plain),
                DiffLine::Local(text) => (format!("- {text}"), Tone::Removed),
                DiffLine::Remote(text) => (format!("+ {text}"), Tone::Added),
            };
            folded = false;
            lines.push((text.into(), tone));
        }
    }
    lines
}

/// Unchanged lines shown around each change in the conflict dialog.
const CONTEXT: usize = 2;

/// What a background sync hands back to the UI thread.
type SyncResult = Result<(SyncOutcome, Config, String, SyncEngine<GistBackend>), SyncError>;

impl Workspace {
    /// Runs one sync. `resolutions` settles conflicts the previous run reported.
    pub(crate) fn run_sync(
        &mut self,
        resolutions: BTreeMap<String, Resolution>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sync.running {
            return;
        }
        self.sync.running = true;
        self.resolve_secrets(
            vec![TOKEN_KEY.to_owned(), PASSPHRASE_KEY.to_owned()],
            window,
            cx,
            Box::new(move |this, secrets, window, cx| {
                let (Some(token), Some(passphrase)) =
                    (secrets.get(TOKEN_KEY).cloned(), secrets.get(PASSPHRASE_KEY).cloned())
                else {
                    this.sync.running = false;
                    this.sync_notice(
                        tr("Set the GitHub token and the sync passphrase under Settings, Config sync."),
                        window,
                        cx,
                    );
                    return;
                };
                this.start_sync(token, passphrase, resolutions, window, cx);
            }),
        );
    }

    fn start_sync(
        &mut self,
        token: Zeroizing<String>,
        passphrase: Zeroizing<String>,
        resolutions: BTreeMap<String, Resolution>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut config = self.config.clone();
        let gist = gist_id(&config);
        let excluded = excluded(&config);
        let dir = sync_dir();
        // Real-key flows point the transport at a local fake Gist server.
        let api = crate::test_hooks::var("DUSKTERM_TEST_GIST_API")
            .and_then(|api| api.into_string().ok())
            .unwrap_or_else(|| API.to_owned());
        let job = cx.background_executor().spawn(async move {
            let backend = GistBackend::new(&api, &token, &gist);
            let crypto = SyncCrypto::new(&passphrase, KdfCost::DEFAULT);
            let mut engine = SyncEngine::new(backend, crypto, dir, &device_name(), excluded);
            let outcome = engine.sync(&mut config, &resolutions)?;
            let id = engine.backend().gist_id().to_owned();
            Ok((outcome, config, id, engine))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result: SyncResult = job.await;
            let _ = this.update_in(cx, |this, window, cx| this.finish_sync(result, window, cx));
        })
        .detach();
    }

    fn finish_sync(&mut self, result: SyncResult, window: &mut Window, cx: &mut Context<Self>) {
        self.sync.running = false;
        let (outcome, synced, id, mut engine) = match result {
            Ok(done) => done,
            Err(error) => {
                // A failed automatic run retries later, waiting longer each time.
                self.sync.backoff = (self.sync.backoff * 2).clamp(60, 3600);
                self.schedule_periodic_sync(self.sync.backoff, window, cx);
                if self.sync.quiet {
                    tracing::warn!(%error, "automatic config sync failed");
                } else {
                    self.sync_notice(
                        &format!("{}: {}", tr("Sync failed"), error_text(&error)),
                        window,
                        cx,
                    );
                }
                self.sync.quiet = false;
                return;
            }
        };
        self.sync.backoff = 0;
        self.schedule_periodic_sync(PERIOD_SECS, window, cx);
        let message = match &outcome {
            SyncOutcome::Conflicts(_) => {
                self.ask_sync_conflict(engine.conflict_texts(), window, cx);
                return;
            }
            SyncOutcome::UpToDate => tr("Settings are up to date.").to_owned(),
            SyncOutcome::Pushed => tr("Settings uploaded.").to_owned(),
            SyncOutcome::Pulled { .. } | SyncOutcome::Merged { .. } => {
                tr("Settings downloaded and applied.").to_owned()
            }
        };
        let mut next = if matches!(
            outcome,
            SyncOutcome::Pulled { .. } | SyncOutcome::Merged { .. }
        ) {
            synced
        } else {
            self.config.clone()
        };
        if gist_id(&next) != id {
            set_value(&mut next, "gist_id", toml::Value::String(id));
        }
        if next != self.config {
            self.sync.from_remote = true;
            self.commit_config(next, cx);
            self.sync.from_remote = false;
        }
        // The base is recorded only once the new settings are saved, as the engine requires.
        if let Err(error) = engine.commit() {
            tracing::warn!(%error, "could not record the sync state");
        }
        if !self.sync.quiet {
            self.sync_notice(&message, window, cx);
        }
        self.sync.quiet = false;
    }

    /// Tabby-style message box with both sides of every conflicting section, changed lines
    /// colored. The texts are the bundle's, so module settings and device state never show.
    fn ask_sync_conflict(
        &mut self,
        conflicts: &[Conflict],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lines = conflict_lines(conflicts);
        if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_SYNC_DUMP") {
            let text: Vec<&str> = lines.iter().map(|(line, _)| line.as_ref()).collect();
            let text = text.join("\n");
            let _ = std::fs::write(path, text);
        }
        let sections: Vec<String> = conflicts.iter().map(|c| c.section.clone()).collect();
        self.show_sync_dialog(
            "Settings changed on both sides",
            &["Keep local", "Use remote", "Cancel"],
            lines,
            Box::new(move |this, choice, window, cx| {
                let side = match choice {
                    0 => Resolution::KeepLocal,
                    1 => Resolution::KeepRemote,
                    _ => return,
                };
                let resolutions = sections.iter().map(|name| (name.clone(), side)).collect();
                this.sync.quiet = false;
                this.run_sync(resolutions, window, cx);
            }),
            window,
            cx,
        );
    }

    fn show_sync_dialog(
        &mut self,
        message: &str,
        buttons: &[&str],
        lines: Vec<(SharedString, Tone)>,
        done: DialogDone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        // The last button cancels and starts highlighted, as Tabby's warnings.
        let cancel = buttons.len().saturating_sub(1);
        let dialog = cx.new(|cx| {
            MessageBox::new(
                message.to_owned(),
                buttons,
                cancel,
                cancel,
                theme,
                window,
                cx,
            )
            .with_lines(lines)
        });
        let mut done = Some(done);
        let subscription = cx.subscribe_in(&dialog, window, move |this, _, event, window, cx| {
            let MessageBoxEvent(choice) = *event;
            this.sync.dialog = None;
            this.after_change(window, cx);
            if let Some(done) = done.take() {
                done(this, choice, window, cx);
            }
            cx.notify();
        });
        self.sync.dialog = Some((dialog, subscription));
        cx.notify();
    }

    /// The Config sync page's "Restore a snapshot": the snapshots, newest first.
    pub(crate) fn open_sync_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshots = match snapshots_in(&sync_dir()) {
            Ok(snapshots) => snapshots,
            Err(error) => {
                self.sync_notice(&error_text(&error), window, cx);
                return;
            }
        };
        if snapshots.is_empty() {
            self.sync_notice(
                tr("No snapshots yet: one is saved before every download."),
                window,
                cx,
            );
            return;
        }
        let items = snapshots
            .iter()
            .rev()
            .map(|path| {
                let seconds = describe_snapshot(path)
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|elapsed| elapsed.as_secs());
                PaletteItem {
                    id: path.to_string_lossy().into_owned(),
                    title: tr_with(
                        "Modified on {date}",
                        &[("date", &crate::sftp_format::date(seconds))],
                    ),
                    detail: None,
                }
            })
            .collect();
        self.open_overlay(PaletteKind::SyncRestore, items, String::new(), window, cx);
    }

    /// Asks before replacing the settings with the chosen snapshot.
    pub(crate) fn ask_sync_restore(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = std::path::PathBuf::from(id);
        self.show_sync_dialog(
            "Replace the current settings with this snapshot?",
            &["Restore", "Cancel"],
            Vec::new(),
            Box::new(move |this, choice, window, cx| {
                if choice == 0 {
                    this.restore_sync_snapshot(&path, window, cx);
                }
            }),
            window,
            cx,
        );
    }

    fn restore_sync_snapshot(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The settings being replaced become the newest snapshot, so a wrong choice can be undone.
        let mut restored = match restore_snapshot(&sync_dir(), path, &self.config) {
            Ok(config) => config,
            Err(error) => {
                self.sync_notice(
                    &format!("{}: {}", tr("Restore failed"), error_text(&error)),
                    window,
                    cx,
                );
                return;
            }
        };
        // The sync settings of today stay, so an older snapshot does not lose the Gist.
        match self.config.module_settings.get("sync") {
            Some(sync) => {
                restored
                    .module_settings
                    .insert("sync".to_owned(), sync.clone());
            }
            None => {
                restored.module_settings.remove("sync");
            }
        }
        restored.sanitize();
        self.commit_config(restored, cx);
        self.sync_notice(tr("Snapshot restored."), window, cx);
    }

    fn sync_notice(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        tracing::info!(message, "config sync");
        if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_SYNC_DUMP") {
            let _ = std::fs::write(path, message);
        }
        let items = vec![PaletteItem {
            id: String::new(),
            title: message.to_owned(),
            detail: None,
        }];
        self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
    }

    /// With "Sync automatically" on, syncs quietly again after `seconds`.
    fn schedule_periodic_sync(
        &mut self,
        seconds: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !flag(&self.config, "auto", false) {
            return;
        }
        self.sync.auto = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(seconds))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sync.quiet = true;
                this.run_sync(BTreeMap::new(), window, cx);
            });
        }));
    }

    /// Tabby's "Sync automatically": after the user changes settings, sync quietly a little later.
    pub(crate) fn schedule_auto_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync.from_remote || !flag(&self.config, "auto", false) {
            return;
        }
        self.sync.auto = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(10))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sync.quiet = true;
                this.run_sync(BTreeMap::new(), window, cx);
            });
        }));
    }
}

/// A sync failure in the interface language. Detail from the network or the system stays as it is.
fn error_text(error: &SyncError) -> String {
    use dt_mod_sync_gist::BackendError;
    match error {
        SyncError::Backend(BackendError::RevisionChanged) => {
            tr("The remote changed during the sync").to_owned()
        }
        SyncError::Backend(BackendError::Transport(detail)) => {
            tr_with("Remote storage failed: {detail}", &[("detail", detail)])
        }
        SyncError::Decrypt => tr("Wrong sync passphrase, or the data was modified").to_owned(),
        SyncError::Corrupt(detail) => {
            tr_with("The sync data is damaged: {detail}", &[("detail", detail)])
        }
        SyncError::NewerSchema(schema) => tr_with(
            "The remote was written by a newer version (schema {schema})",
            &[("schema", &schema.to_string())],
        ),
        SyncError::Rollback => {
            tr("The remote holds an older version than this device has seen").to_owned()
        }
        SyncError::Crypto => tr("Cryptographic operation failed").to_owned(),
        SyncError::Io(error) => tr_with(
            "Sync file error: {detail}",
            &[("detail", &error.to_string())],
        ),
        SyncError::State => tr("Could not save local sync state").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_lines_color_the_changed_key() {
        let conflicts = [Conflict {
            section: "settings".to_owned(),
            local: "[general]\na = 1\nb = 2\nc = 3\n[terminal]\nfont_size = 14.0\n".to_owned(),
            remote: "[general]\na = 1\nb = 2\nc = 3\n[terminal]\nfont_size = 16.0\n".to_owned(),
        }];
        let lines: Vec<(String, Tone)> = conflict_lines(&conflicts)
            .into_iter()
            .map(|(text, tone)| (text.to_string(), tone))
            .collect();
        assert_eq!(
            lines[2..],
            [
                ("[settings]".to_owned(), Tone::Heading),
                ("  ...".to_owned(), Tone::Plain),
                ("  c = 3".to_owned(), Tone::Plain),
                ("  [terminal]".to_owned(), Tone::Plain),
                ("- font_size = 14.0".to_owned(), Tone::Removed),
                ("+ font_size = 16.0".to_owned(), Tone::Added),
            ]
        );
    }
}
