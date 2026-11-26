#![allow(clippy::unwrap_used, clippy::expect_used)]
use dt_mod_save_output::OutputLog;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("log-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// 2026-11-26 10:20:30 UTC.
fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_795_688_430)
}

fn logged(name: &str, chunks: &[&[u8]]) -> String {
    let mut log = OutputLog::create(&dir(name), "t", now()).unwrap();
    for chunk in chunks {
        log.write(chunk).unwrap();
    }
    log.flush().unwrap();
    std::fs::read_to_string(log.path()).unwrap()
}

#[test]
fn log_strips_escapes() {
    assert_eq!(
        logged("strip", &[b"\x1b[31mred\x1b[0m\r\nok\n"]),
        "red\nok\n"
    );
}

#[test]
fn escape_split_across_writes() {
    assert_eq!(logged("split", &[b"a\x1b[3", b"1mb\x1b", b"[0mc"]), "abc");
    assert_eq!(logged("split-osc", &[b"a\x1b]0;ti", b"tle\x07b"]), "ab");
}

#[test]
fn osc_ends_with_bel_or_st() {
    assert_eq!(logged("osc-bel", &[b"a\x1b]0;x\x07b"]), "ab");
    assert_eq!(
        logged("osc-st", &[b"a\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\"]),
        "alink"
    );
    assert_eq!(logged("osc-st-split", &[b"a\x1b]0;x\x1b", b"\\b"]), "ab");
}

#[test]
fn other_escapes_are_dropped() {
    // Charset designation, keypad mode, cursor save, DCS string.
    assert_eq!(
        logged("other", &[b"a\x1b(Bb\x1b=c\x1b7d\x1bPq1;2\x1b\\e"]),
        "abcde"
    );
}

#[test]
fn carriage_return_rules() {
    assert_eq!(logged("crlf", &[b"a\r\nb"]), "a\nb");
    assert_eq!(logged("crlf-split", &[b"a\r", b"\nb"]), "a\nb");
    // A lone CR starts a new line, so every progress update is kept.
    assert_eq!(logged("cr", &[b"10%\r20%\r\n"]), "10%\n20%\n");
    assert_eq!(logged("cr-split", &[b"10%\r", b"20%"]), "10%\n20%");
}

#[test]
fn text_tabs_and_utf8_stay() {
    assert_eq!(
        logged("text", &[b"caf\xc3\xa9\tok\x08\x07\n"]),
        "caf\u{e9}\tok\n"
    );
}

#[test]
fn unsafe_title_gives_safe_name() {
    let log = OutputLog::create(&dir("name"), "a/b:c", now()).unwrap();
    let name = log.path().file_name().unwrap().to_str().unwrap();
    assert!(!name.contains('/') && !name.contains(':'));
    assert_eq!(name, "a_b_c-2026-11-26_10-20-30.log");
    let empty = OutputLog::create(&dir("name2"), "..", now()).unwrap();
    assert!(
        empty
            .path()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("-2026-11-26_10-20-30.log")
    );
}

#[test]
fn same_second_does_not_overwrite() {
    let folder = dir("twice");
    let mut first = OutputLog::create(&folder, "t", now()).unwrap();
    first.write(b"one").unwrap();
    let second = OutputLog::create(&folder, "t", now()).unwrap();
    assert_ne!(first.path(), second.path());
}

#[test]
fn flush_on_drop() {
    let path = {
        let mut log = OutputLog::create(&dir("drop"), "t", now()).unwrap();
        log.write(b"hello\nworld").unwrap();
        log.path().to_owned()
    };
    assert_eq!(std::fs::read_to_string(path).unwrap(), "hello\nworld");
}

#[cfg(unix)]
#[test]
fn log_files_and_folder_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let folder = dir("mode");
    let log = OutputLog::create(&folder.join("sub"), "t", now()).unwrap();
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(log.path()), 0o600);
    assert_eq!(mode(&folder.join("sub")), 0o700);
}
