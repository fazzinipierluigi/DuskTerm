//! `DuskTerm` updater module.

mod apply;
mod manifest;

pub use apply::{ApplyPlan, MAX_DOWNLOAD, apply, apply_with, cleanup_old, download, plan_for};
pub use ed25519_dalek::VerifyingKey;

pub use manifest::{
    Artifact, DEV_PUBLIC_KEY, PUBLIC_KEY, RELEASE_PUBLIC_KEY, TARGET, UpdateError, UpdateManifest,
    Version, pick, trusted_key, verify_manifest,
};
