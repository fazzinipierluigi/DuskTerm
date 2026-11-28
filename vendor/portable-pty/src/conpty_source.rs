//! DuskTerm patch: which ConPTY implementation the pseudo console uses.
//!
//! A `conpty.dll` shipped next to the executable (Microsoft's ConPTY package, which starts the
//! `OpenConsole.exe` beside it as the console host) is preferred over the system ConPTY in
//! kernel32. The DLL is opened only by its full path in the executable's directory, never by
//! bare name through the DLL search path, so a `conpty.dll` in the current directory or on
//! `PATH` is never picked up. `DUSKTERM_CONPTY=system` forces kernel32.
//!
//! The choice is plain path logic, kept apart from the Win32 loading so it is tested on every
//! platform.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// File name of the bundled ConPTY, looked up in the executable's directory only.
pub const BUNDLED_DLL: &str = "conpty.dll";
/// Environment variable that forces the system ConPTY when set to `system`.
pub const FORCE_ENV: &str = "DUSKTERM_CONPTY";

/// The ConPTY implementation in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConptySource {
    /// `conpty.dll` from the executable's directory.
    Bundled,
    /// The system ConPTY in kernel32.
    System,
}

impl ConptySource {
    /// `bundled` or `system`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bundled => "bundled",
            Self::System => "system",
        }
    }
}

/// The bundled DLL to try: `conpty.dll` in `exe_dir` when that file exists, unless `force` is
/// `system` (any case, surrounding spaces ignored).
#[must_use]
pub fn bundled_path(exe_dir: Option<&Path>, force: Option<&OsStr>) -> Option<PathBuf> {
    let forced = force
        .and_then(OsStr::to_str)
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("system"));
    if forced {
        return None;
    }
    let path = exe_dir?.join(BUNDLED_DLL);
    path.is_file().then_some(path)
}

/// Picks the ConPTY functions: the bundled DLL when [`bundled_path`] finds one and
/// `open_bundled` resolves its entry points, else `system`.
pub fn select<T>(
    exe_dir: Option<&Path>,
    force: Option<&OsStr>,
    system: T,
    open_bundled: impl FnOnce(&Path) -> Option<T>,
) -> (T, ConptySource) {
    match bundled_path(exe_dir, force).and_then(|path| open_bundled(&path)) {
        Some(bundled) => (bundled, ConptySource::Bundled),
        None => (system, ConptySource::System),
    }
}
