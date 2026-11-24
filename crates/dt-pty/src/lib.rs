//! Local PTY sessions and shell detection.

mod integration;
mod session;
mod shell;

pub use integration::inject_integration;
pub use session::{PtyError, PtySession, PtySink, SpawnConfig, TerminalBackend};
pub use shell::{CommandSpec, detect_default_shell};
