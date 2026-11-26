//! `DuskTerm` updater module.

mod manifest;

pub use ed25519_dalek::VerifyingKey;

pub use manifest::{
    Artifact, DEV_PUBLIC_KEY, PUBLIC_KEY, RELEASE_PUBLIC_KEY, TARGET, UpdateError, UpdateManifest,
    Version, pick, trusted_key, verify_manifest,
};
