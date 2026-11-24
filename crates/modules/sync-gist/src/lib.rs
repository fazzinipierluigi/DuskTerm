//! `DuskTerm` sync-gist module: end-to-end encrypted settings sync with three-way merge.
//!
//! All behavior sits behind [`SyncBackend`]. The GitHub transport is a separate layer.

mod bundle;
mod crypto;
mod engine;

pub use bundle::{SECTIONS, Sections};
pub use crypto::{KdfCost, SyncCrypto};
pub use engine::{
    BackendError, Remote, Resolution, SyncBackend, SyncEngine, SyncError, SyncOutcome,
};
