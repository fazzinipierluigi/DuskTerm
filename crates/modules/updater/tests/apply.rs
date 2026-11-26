//! Verified download and safe replace, against a one-shot local server. No network.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_http::Client;
use dt_mod_updater::{
    ApplyPlan, Artifact, MAX_DOWNLOAD, UpdateError, apply, apply_with, cleanup_old, download,
    download_within, plan_for,
};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A fresh empty directory under the target directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let path = base.join(format!("updater-apply-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn entries(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hex_sha256(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut out, byte| {
            write!(out, "{byte:02x}").unwrap();
            out
        })
}

fn payload(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from(index % 251).unwrap())
        .collect()
}

/// How the one-shot server answers.
enum Answer {
    /// `content-length` announced (or not), then `body`, then the connection closes.
    Body {
        length: Option<usize>,
        body: Vec<u8>,
    },
    /// No `content-length`; sends `body` and then keeps the connection open until released.
    Hold {
        body: Vec<u8>,
        release: mpsc::Receiver<()>,
    },
}

/// Serves one GET and returns its URL; the thread returns the request head it read.
fn serve(answer: Answer) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/duskterm", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut chunk = [0; 4096];
        while !String::from_utf8_lossy(&request).contains("\r\n\r\n") {
            let read = stream.read(&mut chunk).unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&chunk[..read]);
        }
        match answer {
            Answer::Body { length, body } => {
                let length = length.map_or_else(String::new, |length| {
                    format!("content-length: {length}\r\n")
                });
                let head = format!("HTTP/1.1 200 OK\r\n{length}connection: close\r\n\r\n");
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
            Answer::Hold { body, release } => {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n");
                let _ = stream.write_all(&body);
                let _ = stream.flush();
                let _ = release.recv_timeout(Duration::from_secs(20));
            }
        }
        String::from_utf8_lossy(&request).into_owned()
    });
    (url, handle)
}

fn artifact(url: &str, bytes: &[u8]) -> Artifact {
    Artifact {
        url: url.to_owned(),
        sha256: hex_sha256(bytes),
        size: bytes.len() as u64,
    }
}

#[test]
fn good_download_passes() {
    let dir = TempDir::new("good");
    let bytes = payload(200_000);
    let (url, server) = serve(Answer::Body {
        length: Some(bytes.len()),
        body: bytes.clone(),
    });
    let path = download(&Client::new(), &artifact(&url, &bytes), &dir.0).unwrap();
    let request = server.join().unwrap().to_ascii_lowercase();
    assert_eq!(path.parent(), Some(dir.0.as_path()));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(dir.entries().len(), 1);
    // The size and checksum are of the file as served: no compressed answer is asked for.
    assert!(
        request.contains("accept-encoding: identity\r\n"),
        "{request}"
    );
    assert!(!request.contains("gzip"), "{request}");
    // Only this user can read the download before it is installed.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn stalled_download_times_out() {
    let dir = TempDir::new("stalled");
    let bytes = payload(100_000);
    // Half the body, then nothing: the server neither sends nor closes.
    let (release, wait) = mpsc::channel();
    let (url, server) = serve(Answer::Hold {
        body: bytes[..50_000].to_vec(),
        release: wait,
    });
    let started = Instant::now();
    let never = AtomicBool::new(false);
    let result = download_within(
        &Client::new(),
        &artifact(&url, &bytes),
        &dir.0,
        Duration::from_secs(1),
        &never,
    );
    let elapsed = started.elapsed();
    release.send(()).unwrap();
    server.join().unwrap();
    assert!(matches!(result, Err(UpdateError::Http(_))), "{result:?}");
    assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
    assert!(dir.entries().is_empty(), "{:?}", dir.entries());
}

#[test]
fn cancelled_download_stops() {
    let dir = TempDir::new("cancelled");
    let bytes = payload(100_000);
    // Nothing accepts on this listener: a cancelled download must not even connect.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/duskterm", listener.local_addr().unwrap());
    let cancel = AtomicBool::new(true);
    let result = download_within(
        &Client::new(),
        &artifact(&url, &bytes),
        &dir.0,
        Duration::from_secs(30),
        &cancel,
    );
    assert!(matches!(result, Err(UpdateError::Cancelled)), "{result:?}");
    assert!(dir.entries().is_empty(), "{:?}", dir.entries());
}

#[test]
fn good_download_without_length_passes() {
    let dir = TempDir::new("good-nolen");
    let bytes = payload(70_000);
    let (url, server) = serve(Answer::Body {
        length: None,
        body: bytes.clone(),
    });
    let path = download(&Client::new(), &artifact(&url, &bytes), &dir.0).unwrap();
    server.join().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn truncated_download_fails() {
    let bytes = payload(100_000);
    for length in [Some(bytes.len()), None] {
        let dir = TempDir::new("truncated");
        let (url, server) = serve(Answer::Body {
            length,
            body: bytes[..bytes.len() - 1].to_vec(),
        });
        let result = download(&Client::new(), &artifact(&url, &bytes), &dir.0);
        server.join().unwrap();
        assert!(
            matches!(result, Err(UpdateError::Size)),
            "{length:?}: {result:?}"
        );
        assert!(dir.entries().is_empty(), "{:?}", dir.entries());
    }
}

#[test]
fn oversized_download_stops() {
    let dir = TempDir::new("oversized");
    let bytes = payload(100_000);
    // The server sends size + 1 bytes and then holds the connection open: a client that read
    // past size + 1 would block here until the server gives up.
    let mut longer = bytes.clone();
    longer.push(0);
    let (release, wait) = mpsc::channel();
    let (url, server) = serve(Answer::Hold {
        body: longer,
        release: wait,
    });
    let started = Instant::now();
    let result = download(&Client::new(), &artifact(&url, &bytes), &dir.0);
    let elapsed = started.elapsed();
    release.send(()).unwrap();
    server.join().unwrap();
    assert!(matches!(result, Err(UpdateError::Size)), "{result:?}");
    assert!(
        elapsed < Duration::from_secs(10),
        "read past size + 1: {elapsed:?}"
    );
    assert!(dir.entries().is_empty(), "{:?}", dir.entries());

    // A longer announced length is refused before the body.
    let (url, server) = serve(Answer::Body {
        length: Some(bytes.len() + 1000),
        body: payload(bytes.len() + 1000),
    });
    let result = download(&Client::new(), &artifact(&url, &bytes), &dir.0);
    server.join().unwrap();
    assert!(matches!(result, Err(UpdateError::Size)), "{result:?}");
    assert!(dir.entries().is_empty(), "{:?}", dir.entries());
}

#[test]
fn absurd_manifest_size_is_refused_before_connecting() {
    let dir = TempDir::new("absurd");
    // Nothing accepts on this listener: a connection attempt would hang until the test fails.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let artifact = Artifact {
        url: format!("http://{}/duskterm", listener.local_addr().unwrap()),
        sha256: "0".repeat(64),
        size: MAX_DOWNLOAD + 1,
    };
    let result = download(&Client::new(), &artifact, &dir.0);
    assert!(matches!(result, Err(UpdateError::Size)), "{result:?}");
    assert!(dir.entries().is_empty(), "{:?}", dir.entries());
}

#[test]
fn wrong_checksum_fails() {
    let dir = TempDir::new("checksum");
    let bytes = payload(50_000);
    let mut swapped = bytes.clone();
    swapped[1234] ^= 0xff;
    let (url, server) = serve(Answer::Body {
        length: Some(swapped.len()),
        body: swapped,
    });
    let result = download(&Client::new(), &artifact(&url, &bytes), &dir.0);
    server.join().unwrap();
    assert!(matches!(result, Err(UpdateError::Checksum)), "{result:?}");
    assert!(dir.entries().is_empty(), "{:?}", dir.entries());
}

#[test]
fn http_error_status_fails_and_leaves_nothing() {
    let dir = TempDir::new("status");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/duskterm", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut chunk = [0; 4096];
        let _ = stream.read(&mut chunk).unwrap();
        let _ = stream.write_all(
            b"HTTP/1.1 404 Not Found\r\ncontent-length: 2\r\nconnection: close\r\n\r\nno",
        );
    });
    let result = download(&Client::new(), &artifact(&url, b"abc"), &dir.0);
    server.join().unwrap();
    assert!(matches!(result, Err(UpdateError::Http(_))), "{result:?}");
    assert!(dir.entries().is_empty(), "{:?}", dir.entries());
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap();
}

fn old_path(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap().to_os_string();
    name.push(".old");
    exe.with_file_name(name)
}

#[test]
fn apply_rename_aside_keeps_old() {
    let dir = TempDir::new("aside");
    let exe = dir.0.join("duskterm.exe");
    let new = dir.0.join("new.part");
    write(&exe, b"old binary");
    write(&new, b"new binary");
    // A stale `.old` from an earlier update is replaced.
    write(&old_path(&exe), b"stale");
    apply_with(ApplyPlan::RenameAside, &exe, &new).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"new binary");
    assert_eq!(std::fs::read(old_path(&exe)).unwrap(), b"old binary");
    assert!(!new.exists());
    cleanup_old(&exe);
    assert!(!old_path(&exe).exists());
    assert_eq!(dir.entries(), ["duskterm.exe"]);
    // Nothing to clean is not an error.
    cleanup_old(&exe);
}

/// The update file is gone before staging: nothing is renamed. A rename that fails after
/// staging is covered by the unit tests in `src/apply.rs`, which inject the failure.
#[test]
fn missing_update_file_keeps_the_binary_aside() {
    let dir = TempDir::new("aside-fail");
    let exe = dir.0.join("duskterm.exe");
    write(&exe, b"old binary");
    let missing = dir.0.join("missing.part");
    assert!(apply_with(ApplyPlan::RenameAside, &exe, &missing).is_err());
    assert_eq!(std::fs::read(&exe).unwrap(), b"old binary");
    assert_eq!(dir.entries(), ["duskterm.exe"]);
}

#[cfg(unix)]
#[test]
fn replace_in_place_keeps_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("in-place");
    let exe = dir.0.join("duskterm");
    let new = dir.0.join("new.part");
    write(&exe, b"#!/bin/sh\necho old\n");
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o750)).unwrap();
    write(&new, b"#!/bin/sh\necho new\n");
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(plan_for(&exe), ApplyPlan::ReplaceInPlace));
    apply(&exe, &new).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"#!/bin/sh\necho new\n");
    let mode = std::fs::metadata(&exe).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o750);
    assert_eq!(dir.entries(), ["duskterm"]);
    // The replaced binary still starts.
    let output = std::process::Command::new(&exe).output().unwrap();
    assert_eq!(output.stdout, b"new\n");
}

#[cfg(unix)]
#[test]
fn missing_update_file_keeps_the_binary_in_place() {
    let dir = TempDir::new("in-place-fail");
    let exe = dir.0.join("duskterm");
    write(&exe, b"old binary");
    assert!(apply_with(ApplyPlan::ReplaceInPlace, &exe, &dir.0.join("missing.part")).is_err());
    assert_eq!(std::fs::read(&exe).unwrap(), b"old binary");
    assert_eq!(dir.entries(), ["duskterm"]);
}

#[test]
fn notify_only_never_touches_the_binary() {
    let dir = TempDir::new("notify");
    let exe = dir.0.join("duskterm");
    let new = dir.0.join("new.part");
    write(&exe, b"old binary");
    write(&new, b"new binary");
    let result = apply_with(ApplyPlan::NotifyOnly(UpdateError::NotWritable), &exe, &new);
    assert!(
        matches!(result, Err(UpdateError::NotWritable)),
        "{result:?}"
    );
    assert_eq!(std::fs::read(&exe).unwrap(), b"old binary");
    assert_eq!(dir.entries(), ["duskterm"]);
}

#[cfg(unix)]
#[test]
fn read_only_binary_is_notify_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("read-only");
    let exe = dir.0.join("duskterm");
    write(&exe, b"old binary");
    // Root writes through any mode bit: the case cannot be built.
    {
        use std::os::unix::fs::MetadataExt;
        if std::fs::metadata(&exe).unwrap().uid() == 0 {
            eprintln!("skipped: running as root");
            return;
        }
    }
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o555)).unwrap();
    assert!(
        matches!(
            plan_for(&exe),
            ApplyPlan::NotifyOnly(UpdateError::NotWritable)
        ),
        "{:?}",
        plan_for(&exe)
    );
    // A writable binary in a read-only directory cannot be renamed over either.
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o555)).unwrap();
    let plan = plan_for(&exe);
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(plan, ApplyPlan::NotifyOnly(UpdateError::NotWritable)),
        "{plan:?}"
    );
    assert_eq!(dir.entries(), ["duskterm"]);
}

#[cfg(target_os = "linux")]
#[test]
fn system_path_is_package_managed() {
    for path in [
        "/usr/bin/duskterm",
        "/opt/duskterm/duskterm",
        "/usr/local/bin/duskterm",
    ] {
        let plan = plan_for(Path::new(path));
        assert!(
            matches!(plan, ApplyPlan::NotifyOnly(UpdateError::PackageManaged)),
            "{path}: {plan:?}"
        );
    }
}

#[test]
fn writable_binary_gets_the_platform_plan() {
    let dir = TempDir::new("platform");
    let exe = dir.0.join("duskterm.exe");
    let new = dir.0.join("new.part");
    write(&exe, b"old binary");
    write(&new, b"new binary");
    let plan = plan_for(&exe);
    if cfg!(windows) {
        assert!(matches!(plan, ApplyPlan::RenameAside), "{plan:?}");
    } else {
        assert!(matches!(plan, ApplyPlan::ReplaceInPlace), "{plan:?}");
    }
    apply(&exe, &new).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"new binary");
    cleanup_old(&exe);
    assert_eq!(dir.entries(), ["duskterm.exe"]);
}

#[test]
fn cleanup_old_sweeps_leftover_update_files() {
    let dir = TempDir::new("sweep");
    let exe = dir.0.join("duskterm.exe");
    write(&exe, b"binary");
    write(&old_path(&exe), b"old binary");
    // No process has this id (it is above every pid_max): a download that was killed.
    write(&dir.0.join(".duskterm-update-999999999-0"), b"partial");
    write(&dir.0.join(".duskterm-probe-999999999-1"), b"");
    // This process's own files may still be in use.
    let own = format!(".duskterm-update-{}-7", std::process::id());
    write(&dir.0.join(&own), b"in progress");
    // Anything else is not the updater's.
    write(&dir.0.join(".duskterm-config"), b"keep");
    write(&dir.0.join("notes.txt"), b"keep");
    cleanup_old(&exe);
    let mut want = vec![
        ".duskterm-config".to_owned(),
        own,
        "duskterm.exe".to_owned(),
        "notes.txt".to_owned(),
    ];
    want.sort();
    assert_eq!(dir.entries(), want);
}
