//! Local PTY sessions and shell detection.

mod integration;
mod limits;
mod session;
mod shell;

pub use integration::inject_integration;
pub use limits::{PriorityClass, ProcessLimits};
pub use session::{PtyError, PtySession, PtySink, SpawnConfig, TerminalBackend, pump};
pub use shell::{CommandSpec, detect_default_shell};
