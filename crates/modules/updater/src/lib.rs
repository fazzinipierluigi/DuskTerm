//! `DuskTerm` updater module: a daily or manual check of a signed feed, a verified download and
//! the safe replacement of the binary. Settings in `[module_settings.updater]`: `url` (the
//! manifest URL, empty turns checks off), `check_on_start` (default true) and `last_check`
//! (Unix seconds). The module is off by default until the public feed exists.
//!
//! The module itself holds no state: the app runs the check on its background executor, so a
//! disabled updater costs no thread, allocation or UI.

mod apply;
mod check;
mod manifest;

pub use apply::{
    ApplyPlan, Downloaded, MAX_DOWNLOAD, READ_TIMEOUT, apply, apply_update, apply_with,
    cleanup_old, download, download_update, download_within, plan_for, recover_update,
};
pub use check::{
    CANARY_FEED, CHECK_INTERVAL, Channel, CheckResult, Checked, STABLE_FEED, Settings, check,
    current_version, due, settings_from,
};
pub use ed25519_dalek::VerifyingKey;

pub use manifest::{
    Artifact, CI_PUBLIC_KEY, DEV_PUBLIC_KEY, EXTRA_FILES, ExtraFile, Pre, PreKind,
    RELEASE_PUBLIC_KEY, TARGET, TRUSTED_KEYS, UpdateError, UpdateManifest, Version, pick,
    trusted_keys, verify_manifest, verify_with_any,
};

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};

pub const ID: &str = "updater";
/// The palette's "Check for updates".
pub const CHECK: &str = "updater.check";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "Updates",
    description: "Check a signed feed for new versions and install them",
    depends_on: &[],
    activation: &[Activation::OnCommand(CHECK)],
    commands: &[CommandDecl {
        id: CHECK,
        title: "Check for updates",
    }],
    // On by default (owner, 2026-11-29): the stable channel's feed is public.
    default_enabled: true,
    estimated_kib: 64,
};

pub static MODULE: Updater = Updater;

pub struct Updater;

struct Active;

impl Module for Updater {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        // The app runs the check: it needs the window to show the answer.
        Ok(CommandOutcome::None)
    }
}
