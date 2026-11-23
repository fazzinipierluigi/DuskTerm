//! Local PTY sessions and shell detection.

mod session;
mod shell;

pub use session::{PtyError, PtySession, PtySink, SpawnConfig};
pub use shell::{CommandSpec, detect_default_shell};
