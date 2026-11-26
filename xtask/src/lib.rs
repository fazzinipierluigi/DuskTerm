//! Library behind `cargo xtask`, kept separate so its logic is testable.

#[cfg(target_os = "linux")]
pub mod bench;
pub mod bundle;
pub mod desktop;
pub mod release_check;
pub mod updater;
pub mod winkit;
