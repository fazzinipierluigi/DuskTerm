//! Which `ConPTY` the pseudo console uses: a `conpty.dll` shipped next to the executable, or the
//! system one in kernel32. The choice is plain path logic, so it is tested on every platform.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_pty::{CONPTY_ENV, ConptySource, select_conpty};
use std::cell::Cell;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

fn exe_dir(name: &str, with_dll: bool) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dt-conpty-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    if with_dll {
        std::fs::write(dir.join("conpty.dll"), b"MZ").unwrap();
    }
    dir
}

#[test]
fn the_environment_variable_name_is_fixed() {
    assert_eq!(CONPTY_ENV, "DUSKTERM_CONPTY");
}

#[test]
fn bundled_dll_next_to_the_exe_is_used() {
    let dir = exe_dir("bundled", true);
    let opened = std::cell::RefCell::new(None);
    let (funcs, source) = select_conpty(Some(&dir), None, "kernel32", |path: &Path| {
        *opened.borrow_mut() = Some(path.to_path_buf());
        Some("bundled")
    });
    assert_eq!((funcs, source), ("bundled", ConptySource::Bundled));
    // Always the full path in the exe directory, never a bare name for the DLL search path.
    assert_eq!(opened.into_inner(), Some(dir.join("conpty.dll")));
    assert_eq!(source.as_str(), "bundled");
}

#[test]
fn missing_dll_falls_back_to_kernel32_without_loading() {
    let dir = exe_dir("missing", false);
    let tried = Cell::new(false);
    let (funcs, source) = select_conpty(Some(&dir), None, "kernel32", |_: &Path| {
        tried.set(true);
        Some("bundled")
    });
    assert_eq!((funcs, source), ("kernel32", ConptySource::System));
    assert!(!tried.get(), "no load attempt without the file");
    assert_eq!(source.as_str(), "system");
}

#[test]
fn dll_without_the_entry_points_falls_back_to_kernel32() {
    let dir = exe_dir("nosymbols", true);
    let (funcs, source) = select_conpty(Some(&dir), None, "kernel32", |_: &Path| None::<&str>);
    assert_eq!((funcs, source), ("kernel32", ConptySource::System));
}

#[test]
fn environment_forces_the_system_conpty() {
    let dir = exe_dir("forced", true);
    for value in ["system", "SYSTEM", " System "] {
        let tried = Cell::new(false);
        let (funcs, source) = select_conpty(
            Some(&dir),
            Some(OsStr::new(value)),
            "kernel32",
            |_: &Path| {
                tried.set(true);
                Some("bundled")
            },
        );
        assert_eq!((funcs, source), ("kernel32", ConptySource::System));
        assert!(!tried.get());
    }
    // Any other value keeps the normal choice.
    let (_, source) = select_conpty(Some(&dir), Some(OsStr::new("bundled")), "k", |_: &Path| {
        Some("b")
    });
    assert_eq!(source, ConptySource::Bundled);
}

#[test]
fn unknown_exe_directory_uses_kernel32() {
    let (funcs, source) = select_conpty(None, None, "kernel32", |_: &Path| Some("bundled"));
    assert_eq!((funcs, source), ("kernel32", ConptySource::System));
}

#[test]
fn off_windows_no_conpty_is_in_use() {
    if !cfg!(windows) {
        assert_eq!(dt_pty::conpty_in_use(), None);
    }
}
