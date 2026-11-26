//! Verified download of an update and the safe replacement of the installed binary.
//!
//! A download is streamed to a temporary file next to the binary, capped at the manifest size,
//! and checked for size and SHA-256 before anything else sees it. Every error path deletes the
//! temporary file, and the installed binary is only touched by renames that either complete or
//! are undone, so the binary that was running still starts after any failure.

use crate::manifest::{Artifact, UpdateError};
use dt_http::Client;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

/// The largest artifact a manifest may announce. The binary budget is 60 MB, so this leaves a
/// wide margin while refusing a manifest that would fill the disk.
pub const MAX_DOWNLOAD: u64 = 512 * 1024 * 1024;

/// How long [`download`] waits for the next bytes before giving up on a stalled server. A slow
/// but steady connection is never cut.
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Prefix of the updater's temporary files beside the binary; `cleanup_old` sweeps the ones
/// a killed process left.
const TEMP_PREFIX: &str = ".duskterm-";
const TEMP_KINDS: [&str; 2] = ["update", "probe"];

type Rename<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

/// How an update can be installed for a given binary.
#[derive(Debug)]
pub enum ApplyPlan {
    /// Unix: rename the new file over the binary, in the same directory.
    ReplaceInPlace,
    /// Windows: rename the running binary to `<exe>.old`, then move the new file in.
    RenameAside,
    /// The binary cannot be replaced; the user is told about the update instead.
    NotifyOnly(UpdateError),
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A file in `dir` with a unique name, deleted on drop unless kept.
struct TempFile {
    path: PathBuf,
    file: Option<File>,
}

impl TempFile {
    /// Creates the file readable by this user only, until it gets the binary's permissions.
    fn create(dir: &Path, what: &str) -> io::Result<Self> {
        loop {
            let name = format!(
                "{TEMP_PREFIX}{what}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let path = dir.join(name);
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file: Some(file),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn file(&mut self) -> io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("temporary file already closed"))
    }

    /// Flushes the data to disk, closes the file and hands over its path.
    fn keep(mut self) -> io::Result<PathBuf> {
        self.file()?.sync_all()?;
        self.file = None;
        Ok(self.release())
    }

    /// Hands over the path without deleting the file.
    fn release(&mut self) -> PathBuf {
        std::mem::take(&mut self.path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        self.file = None;
        if !self.path.as_os_str().is_empty() {
            remove_quietly(&self.path);
        }
    }
}

fn remove_quietly(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(path = %path.display(), %error, "could not remove an update file");
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// [`download_within`] with [`READ_TIMEOUT`] and no cancel.
///
/// # Errors
/// As [`download_within`].
pub fn download(client: &Client, artifact: &Artifact, dir: &Path) -> Result<PathBuf, UpdateError> {
    download_within(client, artifact, dir, READ_TIMEOUT, &AtomicBool::new(false))
}

/// Downloads `artifact` into a new temporary file in `dir` and returns its path once its size
/// and SHA-256 match the manifest.
///
/// Reading stops one byte past `artifact.size`, so a longer answer is never read in full, and
/// no buffer is sized from the manifest. Use the binary's own directory for `dir`, so the
/// final rename stays on one volume.
///
/// # Errors
/// [`UpdateError::Size`] when the manifest size is over [`MAX_DOWNLOAD`] or the body is shorter
/// or longer than it; [`UpdateError::Checksum`] when the bytes differ; [`UpdateError::Http`]
/// for network failures; [`UpdateError::Io`] for local file errors. No file is left in `dir`
/// on any error.
///
/// Each network read waits at most `read_timeout`, and `cancel` is checked before every
/// chunk, so the worker running this never hangs on a stalled server and can be stopped.
/// [`UpdateError::Cancelled`] when `cancel` is set.
pub fn download_within(
    client: &Client,
    artifact: &Artifact,
    dir: &Path,
    read_timeout: Duration,
    cancel: &AtomicBool,
) -> Result<PathBuf, UpdateError> {
    if artifact.size == 0 || artifact.size > MAX_DOWNLOAD {
        return Err(UpdateError::Size);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(UpdateError::Cancelled);
    }
    // The size and checksum are of the file as served: never a compressed answer.
    let mut body = client
        .get_stream(
            &artifact.url,
            &[("accept-encoding", "identity")],
            read_timeout,
        )
        .map_err(|error| UpdateError::Http(error.to_string()))?;
    if body.length().is_some_and(|length| length != artifact.size) {
        return Err(UpdateError::Size);
    }
    let mut temp = TempFile::create(dir, "update")?;
    let mut hasher = Sha256::new();
    let mut capped = (&mut body).take(artifact.size + 1);
    let mut chunk = vec![0; 64 * 1024];
    let mut total = 0_u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::Cancelled);
        }
        let read = match capped.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            // The connection closed before the announced length: a truncated download.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(UpdateError::Size);
            }
            Err(error) => return Err(UpdateError::Http(error.to_string())),
        };
        total += read as u64;
        if total > artifact.size {
            return Err(UpdateError::Size);
        }
        hasher.update(&chunk[..read]);
        temp.file()?.write_all(&chunk[..read])?;
    }
    if total != artifact.size {
        return Err(UpdateError::Size);
    }
    if hex(&hasher.finalize()) != artifact.sha256 {
        return Err(UpdateError::Checksum);
    }
    Ok(temp.keep()?)
}

fn parent(exe: &Path) -> &Path {
    exe.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn old_path(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    exe.with_file_name(name)
}

/// Whether a package manager owns `exe`: a system prefix, or `dpkg`/`rpm` knows the file.
/// A missing `dpkg` or `rpm` only means that tool cannot claim it.
#[cfg(target_os = "linux")]
fn package_managed(exe: &Path) -> bool {
    use std::process::{Command, Stdio};
    let system = |path: &Path| path.starts_with("/usr") || path.starts_with("/opt");
    let canonical = fs::canonicalize(exe).ok();
    if system(exe) || canonical.as_deref().is_some_and(system) {
        return true;
    }
    let path = canonical.as_deref().unwrap_or(exe);
    if !path.is_absolute() {
        return false;
    }
    [("dpkg", "-S"), ("rpm", "-qf")].iter().any(|(tool, flag)| {
        Command::new(tool)
            .arg(flag)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

fn not_writable(error: io::Error) -> UpdateError {
    if matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    ) {
        UpdateError::NotWritable
    } else {
        UpdateError::Io(error)
    }
}

/// Checks that the user can write `exe` and create files beside it.
///
/// A probe file in the directory proves the directory is writable, and on Unix its owner is
/// this process's user, which the binary's owner and mode bits are compared with. Asking the
/// kernel instead would need `unsafe`, which the workspace forbids.
fn check_writable(exe: &Path) -> Result<(), UpdateError> {
    let meta = fs::metadata(exe)?;
    let probe = TempFile::create(parent(exe), "probe").map_err(not_writable)?;
    let probe_meta = fs::metadata(&probe.path)?;
    drop(probe);
    #[cfg(unix)]
    let writable = {
        use std::os::unix::fs::MetadataExt;
        let mode = meta.mode();
        if probe_meta.uid() == 0 {
            true
        } else if meta.uid() == probe_meta.uid() {
            mode & 0o200 != 0
        } else if meta.gid() == probe_meta.gid() {
            mode & 0o020 != 0
        } else {
            mode & 0o002 != 0
        }
    };
    #[cfg(not(unix))]
    let writable = {
        let _ = probe_meta;
        !meta.permissions().readonly()
    };
    if writable {
        Ok(())
    } else {
        Err(UpdateError::NotWritable)
    }
}

/// How an update can replace `exe`: never for a package-managed or non-writable binary.
#[must_use]
pub fn plan_for(exe: &Path) -> ApplyPlan {
    #[cfg(target_os = "linux")]
    if package_managed(exe) {
        return ApplyPlan::NotifyOnly(UpdateError::PackageManaged);
    }
    if let Err(error) = check_writable(exe) {
        return ApplyPlan::NotifyOnly(error);
    }
    if cfg!(windows) {
        ApplyPlan::RenameAside
    } else {
        ApplyPlan::ReplaceInPlace
    }
}

/// Replaces `exe` with the verified file `new`, by [`plan_for`].
///
/// # Errors
/// As [`apply_with`].
pub fn apply(exe: &Path, new: &Path) -> Result<(), UpdateError> {
    apply_with(plan_for(exe), exe, new)
}

/// Replaces `exe` with the verified file `new` by `plan`. The new file gets the old file's
/// permissions. `new` is consumed: moved into place on success, deleted on any error.
///
/// # Errors
/// The [`ApplyPlan::NotifyOnly`] error, or the file error that stopped the replacement. The
/// binary at `exe` is then the old one, unchanged.
///
/// [`UpdateError::LeftAside`] is the one exception: the binary could be neither replaced nor
/// renamed back, so it is at `<exe>.old`, and `new` and its staged copy are kept for the user
/// to put one of them back by hand.
pub fn apply_with(plan: ApplyPlan, exe: &Path, new: &Path) -> Result<(), UpdateError> {
    apply_by(plan, exe, new, &|from, to| fs::rename(from, to))
}

/// [`apply_with`] with the rename given, so tests can make any rename fail.
fn apply_by(plan: ApplyPlan, exe: &Path, new: &Path, rename: Rename) -> Result<(), UpdateError> {
    let result = match plan {
        ApplyPlan::ReplaceInPlace => staged(exe, new, |source| {
            rename(source, exe)?;
            sync_dir(parent(exe));
            Ok(())
        }),
        ApplyPlan::RenameAside => staged(exe, new, |source| rename_aside(exe, source, rename)),
        ApplyPlan::NotifyOnly(error) => Err(error),
    };
    if result
        .as_ref()
        .is_err_and(|error| !matches!(error, UpdateError::LeftAside(_)))
    {
        remove_quietly(new);
    }
    result
}

/// Gives `install` a copy of `new` in the binary's directory, with the binary's permissions,
/// so the final rename is atomic and on one volume.
fn staged(
    exe: &Path,
    new: &Path,
    install: impl FnOnce(&Path) -> Result<(), UpdateError>,
) -> Result<(), UpdateError> {
    let permissions = fs::metadata(exe)?.permissions();
    let dir = parent(exe);
    let mut copy = None;
    if new.parent().filter(|from| !from.as_os_str().is_empty()) != Some(dir) {
        let mut temp = TempFile::create(dir, "update")?;
        io::copy(&mut File::open(new)?, temp.file()?)?;
        temp.file()?.sync_all()?;
        temp.file = None;
        copy = Some(temp);
    }
    let source = copy.as_ref().map_or(new, |temp| temp.path.as_path());
    fs::set_permissions(source, permissions)?;
    match install(source) {
        Ok(()) => {
            if let Some(mut temp) = copy {
                // Moved into place: nothing left to delete.
                temp.release();
                remove_quietly(new);
            }
            Ok(())
        }
        Err(error @ UpdateError::LeftAside(_)) => {
            // The staged copy may be the only good binary left: keep it.
            if let Some(mut temp) = copy {
                let kept = temp.release();
                tracing::error!(path = %kept.display(), "kept the update file after a failed update");
            }
            Err(error)
        }
        Err(error) => Err(error),
    }
}

/// Renames `exe` aside to `<exe>.old` and moves `source` in, renaming `exe` back on failure.
/// Windows allows renaming a running executable, not deleting it. When both the move in and
/// the rename back fail, the binary is left at `<exe>.old` and the error says so.
fn rename_aside(exe: &Path, source: &Path, rename: Rename) -> Result<(), UpdateError> {
    let old = old_path(exe);
    match fs::remove_file(&old) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    rename(exe, &old)?;
    if let Err(error) = rename(source, exe) {
        if let Err(back) = rename(&old, exe) {
            tracing::error!(%error, %back, path = %old.display(), "the binary was left aside after a failed update");
            return Err(UpdateError::LeftAside(old));
        }
        return Err(error.into());
    }
    sync_dir(parent(exe));
    Ok(())
}

/// Makes the renames in `dir` durable. Best effort: Windows has no directory handle for it.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Err(error) = File::open(dir).and_then(|handle| handle.sync_all()) {
        tracing::debug!(%error, "could not sync the binary's directory");
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Removes `<exe>.old` left by a Windows update, and the temporary download and probe files a
/// killed or crashed update left beside the binary. Call it at start; an old binary still in
/// use by another process is left for the next start.
///
/// A temporary file is swept only when the process that made it (its name holds the process
/// id) is gone: never this process's own, and on Linux never one whose process still runs. On
/// Windows a file another process still writes cannot be deleted, so it stays.
pub fn cleanup_old(exe: &Path) {
    let old = old_path(exe);
    if let Err(error) = fs::remove_file(&old)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::debug!(path = %old.display(), %error, "old binary not removed yet");
    }
    let Ok(entries) = fs::read_dir(parent(exe)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(leftover_pid) else {
            continue;
        };
        if pid == std::process::id() || process_alive(pid) {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            remove_quietly(&entry.path());
        }
    }
}

/// The process id in a temporary file name `.duskterm-<update|probe>-<pid>-<n>`.
fn leftover_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(TEMP_PREFIX)?;
    let (kind, rest) = rest.split_once('-')?;
    if !TEMP_KINDS.contains(&kind) {
        return None;
    }
    let (pid, counter) = rest.split_once('-')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(counter) {
        return None;
    }
    digits(pid).then(|| pid.parse().ok()).flatten()
}

#[cfg(target_os = "linux")]
fn process_alive(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

#[cfg(not(target_os = "linux"))]
const fn process_alive(_pid: u32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::cell::Cell;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../target/tmp")
            .join(format!("updater-unit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A rename that does the real rename on the calls listed in `real` (1-based) and fails
    /// on the others.
    fn rename_on(real: &'static [u32]) -> impl Fn(&Path, &Path) -> io::Result<()> {
        let call = Cell::new(0);
        move |from, to| {
            call.set(call.get() + 1);
            if real.contains(&call.get()) {
                fs::rename(from, to)
            } else {
                Err(io::Error::other("injected rename failure"))
            }
        }
    }

    /// The update file in another directory, so `staged` makes a copy beside the binary.
    fn setup(name: &str, exe_name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = temp_dir(name);
        let exe = dir.join(exe_name);
        fs::write(&exe, b"old binary").unwrap();
        let downloads = dir.join("downloads");
        fs::create_dir_all(&downloads).unwrap();
        let new = downloads.join("new.part");
        fs::write(&new, b"new binary").unwrap();
        (dir, exe, new)
    }

    #[test]
    fn rename_aside_puts_the_binary_back_when_the_move_in_fails() {
        let dir = temp_dir("aside");
        let exe = dir.join("duskterm.exe");
        fs::write(&exe, b"old binary").unwrap();
        // The binary is renamed aside first; the missing source then fails the move in.
        assert!(
            rename_aside(&exe, &dir.join("missing"), &|from, to| fs::rename(from, to)).is_err()
        );
        assert_eq!(fs::read(&exe).unwrap(), b"old binary");
        assert!(!old_path(&exe).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_move_in_after_staging_restores_the_binary() {
        let (dir, exe, new) = setup("aside-staged", "duskterm.exe");
        // 1: binary aside, 2: move in fails, 3: binary back.
        let result = apply_by(ApplyPlan::RenameAside, &exe, &new, &rename_on(&[1, 3]));
        assert!(matches!(result, Err(UpdateError::Io(_))), "{result:?}");
        assert_eq!(fs::read(&exe).unwrap(), b"old binary");
        assert_eq!(names(&dir), ["downloads", "duskterm.exe"]);
        assert!(!new.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_replace_after_staging_keeps_the_binary() {
        let (dir, exe, new) = setup("in-place-staged", "duskterm");
        let result = apply_by(ApplyPlan::ReplaceInPlace, &exe, &new, &rename_on(&[]));
        assert!(matches!(result, Err(UpdateError::Io(_))), "{result:?}");
        assert_eq!(fs::read(&exe).unwrap(), b"old binary");
        assert_eq!(names(&dir), ["downloads", "duskterm"]);
        assert!(!new.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn double_failure_leaves_the_binary_aside_and_keeps_the_files() {
        let (dir, exe, new) = setup("aside-double", "duskterm.exe");
        // 1: binary aside, 2: move in fails, 3: binary back fails too.
        let result = apply_by(ApplyPlan::RenameAside, &exe, &new, &rename_on(&[1]));
        match &result {
            Err(UpdateError::LeftAside(path)) => assert_eq!(path, &old_path(&exe)),
            other => panic!("{other:?}"),
        }
        let message = result.unwrap_err().to_string();
        assert!(message.contains("duskterm.exe.old"), "{message}");
        // The old binary is at `.old`; neither the download nor its staged copy is deleted,
        // so the user can put either one back by hand.
        assert!(!exe.exists());
        assert_eq!(fs::read(old_path(&exe)).unwrap(), b"old binary");
        assert_eq!(fs::read(&new).unwrap(), b"new binary");
        let staged: Vec<String> = names(&dir)
            .into_iter()
            .filter(|name| name.starts_with(".duskterm-update-"))
            .collect();
        assert_eq!(staged.len(), 1, "{:?}", names(&dir));
        assert_eq!(fs::read(dir.join(&staged[0])).unwrap(), b"new binary");
        fs::remove_dir_all(&dir).unwrap();
    }
}
