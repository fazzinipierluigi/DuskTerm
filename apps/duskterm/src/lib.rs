//! `DuskTerm` application.
#![allow(
    clippy::option_option,
    reason = "outer None means running, inner None means no exit code"
)]

mod app;
pub mod bridge;
pub mod gpu_check;
mod ime;
mod keys;
mod probe;
mod view;

pub use app::run;
