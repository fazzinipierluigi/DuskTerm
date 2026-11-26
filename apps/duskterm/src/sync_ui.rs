//! Config sync through a private GitHub Gist: the settings it reads, and running the engine
//! off the UI thread. The token and the passphrase live in the vault or the keychain.

use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;
use dt_config::Config;
use dt_core::i18n::{tr, tr_with};
use dt_mod_sync_gist::gist::{API, GistBackend};
use dt_mod_sync_gist::{
    KdfCost, Resolution, SECTIONS, SyncCrypto, SyncEngine, SyncError, SyncOutcome,
};
use gpui::{Context, Window};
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
        let dir = dt_config::config_dir().join("sync");
        let job = cx.background_executor().spawn(async move {
            let backend = GistBackend::new(API, &token, &gist);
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
            SyncOutcome::Conflicts(sections) => {
                self.ask_sync_conflict(sections, window, cx);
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

    fn ask_sync_conflict(
        &mut self,
        sections: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = sections.join(", ");
        let items = vec![
            PaletteItem {
                id: String::new(),
                title: tr("Decide later").to_owned(),
                detail: Some(format!("{}: {detail}", tr("Changed on both sides"))),
            },
            PaletteItem {
                id: "local".to_owned(),
                title: tr("Keep this device's settings").to_owned(),
                detail: None,
            },
            PaletteItem {
                id: "remote".to_owned(),
                title: tr("Keep the synced settings").to_owned(),
                detail: None,
            },
        ];
        self.open_overlay(PaletteKind::SyncConflict, items, String::new(), window, cx);
    }

    /// The answer to a conflict: one side for every section, then sync again.
    pub(crate) fn on_sync_conflict(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = match id {
            "local" => Resolution::KeepLocal,
            "remote" => Resolution::KeepRemote,
            _ => return,
        };
        let resolutions = SECTIONS
            .iter()
            .map(|name| ((*name).to_owned(), side))
            .collect();
        self.run_sync(resolutions, window, cx);
    }

    fn sync_notice(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        tracing::info!(message, "config sync");
        if let Ok(path) = std::env::var("DUSKTERM_TEST_SYNC_DUMP") {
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
