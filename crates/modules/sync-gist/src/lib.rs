//! `DuskTerm` sync-gist module: end-to-end encrypted settings sync with three-way merge.
//!
//! All behavior sits behind [`SyncBackend`]. The GitHub transport is [`gist::GistBackend`].

mod module;
pub use module::{ID, MODULE};

mod bundle;
mod crypto;
pub mod diff;
mod engine;
pub mod gist;

pub use bundle::{SECTIONS, Sections};
pub use crypto::{KdfCost, SyncCrypto};
pub use engine::{
    BackendError, Conflict, Remote, Resolution, SyncBackend, SyncEngine, SyncError, SyncOutcome,
    describe_snapshot, read_snapshot, restore_snapshot, snapshots_in,
};
