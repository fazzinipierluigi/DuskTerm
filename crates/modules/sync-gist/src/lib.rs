//! `DuskTerm` sync-gist module: end-to-end encrypted settings sync with three-way merge.
//!
//! All behavior sits behind [`SyncBackend`]. The GitHub transport is [`gist::GistBackend`].

mod bundle;
mod crypto;
mod engine;
pub mod gist;

pub use bundle::{SECTIONS, Sections};
pub use crypto::{KdfCost, SyncCrypto};
pub use engine::{
    BackendError, Remote, Resolution, SyncBackend, SyncEngine, SyncError, SyncOutcome,
};
