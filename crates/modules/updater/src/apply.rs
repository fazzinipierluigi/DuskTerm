//! Verified download of an update and the safe replacement of the installed binary.
//!
//! A download is streamed to a temporary file next to the binary, capped at the manifest size,
//! and checked for size and SHA-256 before anything else sees it. Every error path deletes the
//! temporary file, and the installed binary is only touched by renames that either complete or
//! are undone, so the binary that was running still starts after any failure.

use crate::manifest::{Artifact, EXTRA_FILES, UpdateError};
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
    let source = Source {
        url: &artifact.url,
        sha256: &artifact.sha256,
        size: artifact.size,
    };
    fetch_verified(client, &source, dir, read_timeout, cancel)
}

/// One file to download: where it is and what it must be.
struct Source<'a> {
    url: &'a str,
    sha256: &'a str,
    size: u64,
}

fn fetch_verified(
    client: &Client,
    source: &Source,
    dir: &Path,
    read_timeout: Duration,
    cancel: &AtomicBool,
) -> Result<PathBuf, UpdateError> {
    if source.size == 0 || source.size > MAX_DOWNLOAD {
        return Err(UpdateError::Size);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(UpdateError::Cancelled);
    }
    // The size and checksum are of the file as served: never a compressed answer.
    let mut body = client
        .get_stream(source.url, &[("accept-encoding", "identity")], read_timeout)
        .map_err(|error| UpdateError::Http(error.to_string()))?;
    if body.length().is_some_and(|length| length != source.size) {
        return Err(UpdateError::Size);
    }
    let mut temp = TempFile::create(dir, "update")?;
    let mut hasher = Sha256::new();
    let mut capped = (&mut body).take(source.size + 1);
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
        if total > source.size {
            return Err(UpdateError::Size);
        }
        hasher.update(&chunk[..read]);
        temp.file()?.write_all(&chunk[..read])?;
    }
    if total != source.size {
        return Err(UpdateError::Size);
    }
    if hex(&hasher.finalize()) != source.sha256 {
        return Err(UpdateError::Checksum);
    }
    Ok(temp.keep()?)
}

/// Every verified file of one update, waiting beside the binary. Dropping it deletes them;
/// [`apply_update`] installs them.
#[derive(Debug)]
pub struct Downloaded {
    binary: PathBuf,
    /// Each extra file's name, from [`EXTRA_FILES`], and its download.
    files: Vec<(String, PathBuf)>,
}

impl Drop for Downloaded {
    fn drop(&mut self) {
        if !self.binary.as_os_str().is_empty() {
            remove_quietly(&self.binary);
        }
        for (_, path) in &self.files {
            remove_quietly(path);
        }
    }
}

/// Downloads the binary and every extra file of `artifact` into `dir`, each checked for size
/// and SHA-256 as in [`download_within`], and returns them only when all of them pass.
///
/// Nothing in the install is touched here: a file that fails deletes every file downloaded
/// before it, so the install directory is left exactly as it was.
///
/// # Errors
/// As [`download_within`] for any of the files, and [`UpdateError::Manifest`] for an extra
/// file whose name is not in [`EXTRA_FILES`] (a manifest never gets that far).
pub fn download_update(
    client: &Client,
    artifact: &Artifact,
    dir: &Path,
    read_timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Downloaded, UpdateError> {
    for (index, file) in artifact.files.iter().enumerate() {
        if !EXTRA_FILES.contains(&file.name.as_str()) {
            return Err(UpdateError::Manifest(format!(
                "file {:?} is not an update file",
                file.name
            )));
        }
        // Swapping one name twice would rename the new file over its own `.old` copy.
        if artifact.files[..index]
            .iter()
            .any(|earlier| earlier.name == file.name)
        {
            return Err(UpdateError::Manifest(format!(
                "file {:?} is listed twice",
                file.name
            )));
        }
        if file.size == 0 || file.size > MAX_DOWNLOAD {
            return Err(UpdateError::Size);
        }
    }
    let binary = download_within(client, artifact, dir, read_timeout, cancel)?;
    let mut update = Downloaded {
        binary,
        files: Vec::with_capacity(artifact.files.len()),
    };
    for file in &artifact.files {
        let source = Source {
            url: &file.url,
            sha256: &file.sha256,
            size: file.size,
        };
        let path = fetch_verified(client, &source, dir, read_timeout, cancel)?;
        update.files.push((file.name.clone(), path));
    }
    Ok(update)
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

/// Installs a [`download_update`] result by `plan`: the binary as [`apply_with`] does, and
/// with extra files every file of the update.
///
/// With extra files, every file is staged beside the binary and every stale `<name>.old` is
/// removed before the install is touched. Then each file in turn, the binary first, is
/// renamed aside to `<name>.old` (when it exists) and the new one moved in: a running
/// `OpenConsole.exe` or `duskterm.exe` is renamed, never overwritten. When one step fails,
/// every file already swapped is put back. On Windows the `.old` files stay until
/// [`cleanup_old`] at the next start; replacing in place removes them at once.
///
/// # Errors
/// As [`apply_with`]. When a file cannot be put back during a rollback the error is the one
/// that stopped the update, the `.old` copy is logged, and [`cleanup_old`] restores it.
pub fn apply_update(
    plan: ApplyPlan,
    exe: &Path,
    mut update: Downloaded,
) -> Result<(), UpdateError> {
    let binary = std::mem::take(&mut update.binary);
    let files = std::mem::take(&mut update.files);
    drop(update);
    install_by(plan, exe, &binary, &files, &|from, to| fs::rename(from, to))
}

/// [`apply_with`] with the rename given, so tests can make any rename fail.
fn apply_by(plan: ApplyPlan, exe: &Path, new: &Path, rename: Rename) -> Result<(), UpdateError> {
    install_by(plan, exe, new, &[], rename)
}

/// Installs `new` as `exe` and each extra file as `<exe dir>/<name>`. Without extra files this
/// is exactly the single-binary install of [`apply_with`]. Every download is consumed: moved
/// into place on success, deleted on any error except [`UpdateError::LeftAside`].
fn install_by(
    plan: ApplyPlan,
    exe: &Path,
    new: &Path,
    extras: &[(String, PathBuf)],
    rename: Rename,
) -> Result<(), UpdateError> {
    // An interrupted bundle swap is finished before any update, so its `.old` copies are never
    // taken for stale ones. A bundle install does it under the lock it swaps with.
    let ready = if extras.is_empty() && !matches!(plan, ApplyPlan::NotifyOnly(_)) {
        recover(parent(exe), None).ready()
    } else {
        Ok(())
    };
    let result = ready.and_then(|()| match plan {
        ApplyPlan::NotifyOnly(error) => Err(error),
        ApplyPlan::ReplaceInPlace if extras.is_empty() => staged(exe, new, |source| {
            rename(source, exe)?;
            sync_dir(parent(exe));
            Ok(())
        }),
        ApplyPlan::RenameAside if extras.is_empty() => {
            staged(exe, new, |source| rename_aside(exe, source, rename))
        }
        ApplyPlan::ReplaceInPlace => install_bundle(exe, new, extras, true, rename),
        ApplyPlan::RenameAside => install_bundle(exe, new, extras, false, rename),
    });
    if result
        .as_ref()
        .is_err_and(|error| !matches!(error, UpdateError::LeftAside(_)))
    {
        remove_quietly(new);
        for (_, path) in extras {
            remove_quietly(path);
        }
    }
    result
}

/// A new file copied beside the binary (when it was not there already), with its
/// permissions, ready to be renamed onto `target`.
struct Staged {
    target: PathBuf,
    source: PathBuf,
    /// The copy beside the binary, when the download was elsewhere.
    copy: Option<TempFile>,
    download: PathBuf,
}

impl Staged {
    fn new(
        target: PathBuf,
        download: &Path,
        permissions: fs::Permissions,
    ) -> Result<Self, UpdateError> {
        let dir = parent(&target);
        let mut copy = None;
        if download
            .parent()
            .filter(|from| !from.as_os_str().is_empty())
            != Some(dir)
        {
            let mut temp = TempFile::create(dir, "update")?;
            io::copy(&mut File::open(download)?, temp.file()?)?;
            temp.file()?.sync_all()?;
            temp.file = None;
            copy = Some(temp);
        }
        let source = copy
            .as_ref()
            .map_or_else(|| download.to_owned(), |temp| temp.path.clone());
        fs::set_permissions(&source, permissions)?;
        Ok(Self {
            target,
            source,
            copy,
            download: download.to_owned(),
        })
    }

    /// Moved into place: the copy is gone, and the download it was made from is deleted.
    fn installed(mut self) {
        if let Some(mut temp) = self.copy.take() {
            temp.release();
            remove_quietly(&self.download);
        }
    }

    /// Kept for the user after the binary was left aside.
    fn keep(mut self) {
        if let Some(mut temp) = self.copy.take() {
            let kept = temp.release();
            tracing::error!(path = %kept.display(), "kept the update file after a failed update");
        }
    }
}

/// One file swapped in: whether the file it replaced is at `<target>.old`.
struct Swapped {
    target: PathBuf,
    aside: bool,
}

/// Removes `path` when it exists; any other failure stops the update before it starts.
fn remove_stale(path: &Path) -> Result<(), UpdateError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Swaps every staged file in, the binary first, and puts every swapped file back when one
/// step fails.
fn install_bundle(
    exe: &Path,
    new: &Path,
    extras: &[(String, PathBuf)],
    in_place: bool,
    rename: Rename,
) -> Result<(), UpdateError> {
    let dir = parent(exe);
    // One swap or recovery at a time per install, across every running DuskTerm.
    let lock = match UpdateLock::acquire(dir) {
        Ok(Some(lock)) => lock,
        Ok(None) => return Err(UpdateError::Busy),
        Err(error) => return Err(error.into()),
    };
    recover(dir, Some(&lock)).ready()?;
    let exe_permissions = fs::metadata(exe)?.permissions();
    // Everything is staged before the install is touched, so a copy that fails changes nothing.
    let mut items = Vec::with_capacity(extras.len() + 1);
    items.push(Staged::new(exe.to_owned(), new, exe_permissions.clone())?);
    for (name, download) in extras {
        let target = dir.join(name);
        let permissions = fs::metadata(&target)
            .map_or_else(|_| exe_permissions.clone(), |meta| meta.permissions());
        items.push(Staged::new(target, download, permissions)?);
    }
    for item in &items {
        remove_stale(&old_path(&item.target))?;
    }
    // Before the first rename: what the next start must undo if this process dies mid-swap.
    let mut entries = Vec::with_capacity(items.len() - 1);
    for item in &items[1..] {
        entries.push(JournalEntry {
            name: item
                .target
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            old: file_sha256(&item.target)?,
            new: file_sha256(&item.source)?
                .ok_or_else(|| io::Error::other("staged file missing"))?,
        });
    }
    if let Err(error) = write_journal(dir, &entries) {
        remove_quietly(&dir.join(JOURNAL));
        return Err(error.into());
    }
    let mut done: Vec<Swapped> = Vec::with_capacity(items.len());
    let mut failure = None;
    for item in &items {
        match swap_in(item, rename) {
            Ok(swapped) => done.push(swapped),
            Err((error, stuck)) => {
                failure = Some((error, stuck, item.target.clone()));
                break;
            }
        }
    }
    let Some((error, stuck, target)) = failure else {
        sync_dir(dir);
        remove_journal(dir);
        for item in items {
            item.installed();
        }
        if in_place {
            for swapped in done.iter().filter(|swapped| swapped.aside) {
                remove_quietly(&old_path(&swapped.target));
            }
        }
        return Ok(());
    };
    let undone = roll_back(&done, rename);
    sync_dir(dir);
    if undone && !(stuck && target != exe) {
        remove_journal(dir);
    } else {
        tracing::error!("a failed update could not be fully undone; the next start finishes it");
    }
    if stuck && target == exe {
        // The binary is neither replaced nor back: keep every new file for the user.
        for item in items {
            item.keep();
        }
        return Err(UpdateError::LeftAside(old_path(exe)));
    }
    if stuck {
        tracing::error!(path = %old_path(&target).display(), "a file was left aside after a failed update; it is restored at the next start");
    }
    Err(error.into())
}

/// Renames `item.target` aside (when it exists) and moves the new file in. On failure the
/// target is renamed back; `true` beside the error means that failed too.
fn swap_in(item: &Staged, rename: Rename) -> Result<Swapped, (io::Error, bool)> {
    let old = old_path(&item.target);
    let aside = fs::symlink_metadata(&item.target).is_ok();
    if aside {
        rename(&item.target, &old).map_err(|error| (error, false))?;
    }
    if let Err(error) = rename(&item.source, &item.target) {
        let stuck = aside && rename(&old, &item.target).is_err();
        return Err((error, stuck));
    }
    Ok(Swapped {
        target: item.target.clone(),
        aside,
    })
}

/// Puts back every swapped file, last first. A file that cannot go back stays at its `.old`
/// name, logged, for [`cleanup_old`] to restore.
fn roll_back(done: &[Swapped], rename: Rename) -> bool {
    let mut undone = true;
    for swapped in done.iter().rev() {
        let back = if swapped.aside {
            // The new file is not in use yet, so the old one can be renamed over it.
            rename(&old_path(&swapped.target), &swapped.target)
        } else {
            fs::remove_file(&swapped.target)
        };
        if let Err(error) = back {
            undone = false;
            tracing::error!(path = %swapped.target.display(), %error, "could not undo a file of a failed update");
        }
    }
    undone
}

/// The swap journal beside the binary: one line per extra file, `aside <name> <old sha256>
/// <new sha256>` when the file existed and is renamed to `<name>.old`, `new <name> <new sha256>`
/// when the update adds it. It exists only while files are being swapped, so finding it at
/// start means a swap was cut short. The hashes tell recovery whether the files are still the
/// ones this swap left, and not ones installed since.
const JOURNAL: &str = ".duskterm-bundle-journal";

/// One bundle file of a swap: its name and the SHA-256 of the version before (`None` when the
/// update adds it) and after.
#[derive(Debug, PartialEq, Eq)]
struct JournalEntry {
    name: String,
    old: Option<String>,
    new: String,
}

/// The lowercase hex SHA-256 of `path`, `None` when it does not exist.
fn file_sha256(path: &Path) -> io::Result<Option<String>> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut hasher = Sha256::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => hasher.update(&chunk[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(Some(hex(&hasher.finalize())))
}

fn write_journal(dir: &Path, entries: &[JournalEntry]) -> io::Result<()> {
    use std::fmt::Write as _;
    let mut text = String::new();
    for entry in entries {
        let _ = match &entry.old {
            Some(old) => writeln!(text, "aside {} {old} {}", entry.name, entry.new),
            None => writeln!(text, "new {} {}", entry.name, entry.new),
        };
    }
    let mut file = File::create(dir.join(JOURNAL))?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    sync_dir(dir);
    Ok(())
}

/// The entries of a journal, or `None` when a line is not one this build writes.
fn parse_journal(text: &str) -> Option<Vec<JournalEntry>> {
    let sha = |text: &str| {
        (text.len() == 64
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
        .then(|| text.to_owned())
    };
    let entries = text
        .lines()
        .map(|line| {
            let parts: Vec<&str> = line.split(' ').collect();
            let (name, old, new) = match parts.as_slice() {
                ["aside", name, old, new] => (*name, Some(sha(old)?), sha(new)?),
                ["new", name, new] => (*name, None, sha(new)?),
                _ => return None,
            };
            EXTRA_FILES.contains(&name).then(|| JournalEntry {
                name: name.to_owned(),
                old,
                new,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!entries.is_empty()).then_some(entries)
}

/// What recovery does with one journal entry, decided before any file is changed.
enum Undo {
    /// The file is already the one from before the swap.
    Nothing,
    /// Rename `<name>.old` back over `<name>`.
    Restore,
    /// Remove `<name>`, which the swap added.
    Remove,
}

/// The step that undoes `entry`, or `None` when the files are not the ones the swap left
/// (something else installed them since).
fn undo_step(dir: &Path, entry: &JournalEntry) -> io::Result<Option<Undo>> {
    let target = dir.join(&entry.name);
    let now = file_sha256(&target)?;
    let is_new = now.as_deref() == Some(entry.new.as_str());
    let Some(old) = &entry.old else {
        return Ok(match now {
            None => Some(Undo::Nothing),
            Some(_) if is_new => Some(Undo::Remove),
            Some(_) => None,
        });
    };
    let aside = file_sha256(&old_path(&target))?;
    let aside_is_old = aside.as_deref() == Some(old.as_str());
    let is_old = now.as_deref() == Some(old.as_str());
    Ok(if aside_is_old && (now.is_none() || is_new) {
        // Renamed aside and the new one not moved in yet, or swapped in.
        Some(Undo::Restore)
    } else if aside.is_none() && is_old {
        // Not swapped yet, or already put back.
        Some(Undo::Nothing)
    } else {
        None
    })
}

fn remove_journal(dir: &Path) {
    remove_quietly(&dir.join(JOURNAL));
    sync_dir(dir);
}

/// The lock file beside the binary, held while files are swapped or a swap is undone.
const LOCK: &str = ".duskterm-update.lock";

/// An exclusive OS lock on [`LOCK`], released on drop and by the OS when the process dies, so
/// a crash never leaves the install locked. The empty file itself stays: removing it while
/// another process waits to lock it would let two processes each hold a lock on a different
/// file.
struct UpdateLock {
    _file: File,
}

impl UpdateLock {
    /// Takes the lock, or `None` while another process holds it.
    fn acquire(dir: &Path) -> io::Result<Option<Self>> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(dir.join(LOCK))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(error)) => Err(error),
        }
    }
}

/// How an attempt to undo an interrupted swap ended.
enum Recovery {
    /// No journal is left: nothing was interrupted, or it is undone now.
    Done,
    /// Another process holds the update lock; the next start tries again.
    Busy,
    /// A file could not be restored; the journal and every `.old` copy stay.
    Unfinished,
}

impl Recovery {
    /// Whether an update may start now.
    fn ready(self) -> Result<(), UpdateError> {
        match self {
            Self::Done => Ok(()),
            Self::Busy => Err(UpdateError::Busy),
            Self::Unfinished => Err(UpdateError::Interrupted),
        }
    }
}

/// Finishes a swap of the `ConPTY` bundle that a crash or power loss cut short: when the swap
/// journal is in the binary's directory, every bundle file goes back to its version from
/// before the update (all or nothing, so `conpty.dll` and `OpenConsole.exe` always match),
/// then the journal is removed. Call it at start before any tab opens; [`cleanup_old`] and
/// every update call it too. Without a journal it costs one failed file lookup.
///
/// It holds the update lock while it works, so it never undoes the swap of a `DuskTerm` that
/// is updating right now. It checks every file against the hashes in the journal before it
/// changes any: when one is not the version the swap left (the bundle was installed since,
/// for example from the zip), the install is left as it is and the journal and its `.old`
/// copies are removed with a warning.
///
/// Returns `false` when another `DuskTerm` holds the lock or a file could not be restored
/// (another `DuskTerm` still runs it): the journal stays and the next start tries again.
#[must_use]
pub fn recover_update(exe: &Path) -> bool {
    matches!(recover(parent(exe), None), Recovery::Done)
}

fn recover(dir: &Path, held: Option<&UpdateLock>) -> Recovery {
    let journal = dir.join(JOURNAL);
    if fs::symlink_metadata(&journal).is_err() {
        return Recovery::Done;
    }
    let _own = match held {
        Some(_) => None,
        None => match UpdateLock::acquire(dir) {
            Ok(Some(lock)) => Some(lock),
            Ok(None) => return Recovery::Busy,
            Err(error) => {
                tracing::warn!(%error, "could not take the update lock");
                return Recovery::Unfinished;
            }
        },
    };
    let text = match fs::read_to_string(&journal) {
        Ok(text) => text,
        // The holder of the lock finished in the meantime.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Recovery::Done,
        Err(error) => {
            tracing::warn!(%error, "could not read the update journal");
            return Recovery::Unfinished;
        }
    };
    let Some(entries) = parse_journal(&text) else {
        tracing::warn!("removed an update journal this build cannot read");
        remove_journal(dir);
        return Recovery::Done;
    };
    // Decide for the whole journal before any file changes.
    let mut steps = Vec::with_capacity(entries.len());
    for entry in &entries {
        match undo_step(dir, entry) {
            Ok(Some(step)) => steps.push(step),
            Ok(None) => {
                // Not the files this swap left: something installed the bundle since (for
                // example the zip). The install is left as it is; the journal and the `.old`
                // copies it names describe an older state and go.
                tracing::warn!(file = %entry.name, "removed an update journal that no longer matches the install");
                for entry in entries.iter().filter(|entry| entry.old.is_some()) {
                    remove_quietly(&old_path(&dir.join(&entry.name)));
                }
                remove_journal(dir);
                return Recovery::Done;
            }
            Err(error) => {
                tracing::warn!(file = %entry.name, %error, "could not check a file of an interrupted update");
                return Recovery::Unfinished;
            }
        }
    }
    let mut restored = true;
    for (entry, step) in entries.iter().zip(steps) {
        let target = dir.join(&entry.name);
        let result = match step {
            Undo::Nothing => Ok(()),
            Undo::Restore => fs::rename(old_path(&target), &target),
            Undo::Remove => fs::remove_file(&target),
        };
        if let Err(error) = result {
            restored = false;
            tracing::warn!(path = %target.display(), %error, "could not undo an interrupted update");
        }
    }
    if restored {
        remove_journal(dir);
        tracing::info!("undid an update that was interrupted while it replaced files");
        Recovery::Done
    } else {
        Recovery::Unfinished
    }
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
/// The `.old` files are handled under the update lock, after [`recover_update`]; while another
/// `DuskTerm` holds the lock they stay for the next start. This makes the empty lock file
/// `.duskterm-update.lock`, which stays.
///
/// A temporary file is swept only when the process that made it (its name holds the process
/// id) is gone: never this process's own, and on Linux never one whose process still runs. On
/// Windows a file another process still writes cannot be deleted, so it stays.
pub fn cleanup_old(exe: &Path) {
    let dir = parent(exe);
    // The `.old` copies are another DuskTerm's rollback while it swaps: only under the lock.
    match UpdateLock::acquire(dir) {
        Ok(Some(lock)) => {
            let old = old_path(exe);
            if let Err(error) = fs::remove_file(&old)
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::debug!(path = %old.display(), %error, "old binary not removed yet");
            }
            // An interrupted swap is undone first; its `.old` files are the only old copies.
            if matches!(recover(dir, Some(&lock)), Recovery::Done) {
                cleanup_old_files(dir);
            }
        }
        Ok(None) => tracing::debug!("another DuskTerm holds the update lock; old files stay"),
        Err(error) => tracing::debug!(%error, "could not take the update lock; old files stay"),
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

/// Removes the `<name>.old` copies an update left of the files in [`EXTRA_FILES`]. A copy whose
/// file is missing (a rollback that could not finish) is renamed back instead of deleted.
fn cleanup_old_files(dir: &Path) {
    for name in EXTRA_FILES {
        let target = dir.join(name);
        let old = old_path(&target);
        if fs::symlink_metadata(&old).is_err() {
            continue;
        }
        if fs::symlink_metadata(&target).is_ok() {
            if let Err(error) = fs::remove_file(&old) {
                // Still loaded by another DuskTerm: the next start retries.
                tracing::debug!(path = %old.display(), %error, "old update file not removed yet");
            }
        } else if let Err(error) = fs::rename(&old, &target) {
            tracing::warn!(path = %old.display(), %error, "could not restore a file left aside by an update");
        } else {
            tracing::info!(path = %target.display(), "restored a file left aside by an update");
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

    /// The directory's entries without the update lock file, which stays once made.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name != LOCK)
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

    /// An install with the binary and two bundle files, and their new versions downloaded
    /// elsewhere, so each one is staged beside the binary first.
    fn bundle_setup(name: &str) -> (PathBuf, PathBuf, PathBuf, Vec<(String, PathBuf)>) {
        let (dir, exe, new) = setup(name, "duskterm.exe");
        let mut extras = Vec::new();
        for file in ["conpty.dll", "OpenConsole.exe"] {
            fs::write(dir.join(file), format!("old {file}")).unwrap();
            let download = dir.join("downloads").join(format!("{file}.part"));
            fs::write(&download, format!("new {file}")).unwrap();
            extras.push((file.to_owned(), download));
        }
        (dir, exe, new, extras)
    }

    fn assert_old_install(dir: &Path, exe: &Path) {
        assert_eq!(fs::read(exe).unwrap(), b"old binary");
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"old conpty.dll");
        assert_eq!(
            fs::read(dir.join("OpenConsole.exe")).unwrap(),
            b"old OpenConsole.exe"
        );
        assert_eq!(
            names(dir),
            ["OpenConsole.exe", "conpty.dll", "downloads", "duskterm.exe"]
        );
    }

    #[test]
    fn swap_failure_on_the_second_file_rolls_back_the_first_and_the_binary() {
        let (dir, exe, new, extras) = bundle_setup("bundle-rollback");
        // 1: binary aside, 2: binary in, 3: conpty.dll aside, 4: conpty.dll in,
        // 5: OpenConsole.exe aside, 6: OpenConsole.exe in fails, 7-9: everything back.
        let result = install_by(
            ApplyPlan::RenameAside,
            &exe,
            &new,
            &extras,
            &rename_on(&[1, 2, 3, 4, 5, 7, 8, 9]),
        );
        assert!(matches!(result, Err(UpdateError::Io(_))), "{result:?}");
        assert_old_install(&dir, &exe);
        assert!(!new.exists());
        assert!(extras.iter().all(|(_, download)| !download.exists()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_aside_of_the_second_file_rolls_back_the_first_and_the_binary() {
        let (dir, exe, new, extras) = bundle_setup("bundle-aside-fail");
        // 5: OpenConsole.exe aside fails (a file in use that cannot be renamed).
        let result = install_by(
            ApplyPlan::RenameAside,
            &exe,
            &new,
            &extras,
            &rename_on(&[1, 2, 3, 4, 6, 7]),
        );
        assert!(matches!(result, Err(UpdateError::Io(_))), "{result:?}");
        assert_old_install(&dir, &exe);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rollback_that_cannot_restore_the_binary_keeps_a_binary_in_place() {
        let (dir, exe, new, extras) = bundle_setup("bundle-no-restore");
        // The bundle files go back (7, 8); the binary's way back (9) fails, so the new binary
        // stays in place: the install still starts, and the old one waits at `.old`.
        let result = install_by(
            ApplyPlan::RenameAside,
            &exe,
            &new,
            &extras,
            &rename_on(&[1, 2, 3, 4, 5, 7, 8]),
        );
        assert!(matches!(result, Err(UpdateError::Io(_))), "{result:?}");
        assert_eq!(fs::read(&exe).unwrap(), b"new binary");
        assert_eq!(fs::read(old_path(&exe)).unwrap(), b"old binary");
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"old conpty.dll");
        assert_eq!(
            fs::read(dir.join("OpenConsole.exe")).unwrap(),
            b"old OpenConsole.exe"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn binary_neither_swapped_nor_back_is_left_aside_with_every_file_kept() {
        let (dir, exe, new, extras) = bundle_setup("bundle-left-aside");
        // 1: binary aside, 2: move in fails, 3: binary back fails.
        let result = install_by(
            ApplyPlan::RenameAside,
            &exe,
            &new,
            &extras,
            &rename_on(&[1]),
        );
        match &result {
            Err(UpdateError::LeftAside(path)) => assert_eq!(path, &old_path(&exe)),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(old_path(&exe)).unwrap(), b"old binary");
        assert!(new.exists());
        assert!(extras.iter().all(|(_, download)| download.exists()));
        // The bundle files were never touched.
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"old conpty.dll");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stale_old_file_that_cannot_be_removed_stops_before_any_swap() {
        let (dir, exe, new, extras) = bundle_setup("bundle-stale");
        // A directory named like the stale copy cannot be removed as a file.
        fs::create_dir(dir.join("OpenConsole.exe.old")).unwrap();
        let renames = Cell::new(0);
        let result = install_by(ApplyPlan::RenameAside, &exe, &new, &extras, &|from, to| {
            renames.set(renames.get() + 1);
            fs::rename(from, to)
        });
        assert!(result.is_err(), "{result:?}");
        assert_eq!(renames.get(), 0);
        fs::remove_dir(dir.join("OpenConsole.exe.old")).unwrap();
        assert_old_install(&dir, &exe);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_journal_exists_exactly_while_files_are_swapped() {
        let (dir, exe, new, extras) = bundle_setup("bundle-journal");
        let journal = dir.join(JOURNAL);
        let seen = Cell::new(0);
        install_by(ApplyPlan::RenameAside, &exe, &new, &extras, &|from, to| {
            assert!(
                journal.exists(),
                "rename without a journal: {}",
                from.display()
            );
            seen.set(seen.get() + 1);
            fs::rename(from, to)
        })
        .unwrap();
        assert_eq!(seen.get(), 6);
        assert!(!journal.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rollback_that_cannot_finish_keeps_the_journal_for_the_next_start() {
        let (dir, exe, new, extras) = bundle_setup("bundle-journal-kept");
        // 6: OpenConsole.exe in fails, 7: it goes back, 8: conpty.dll back fails, 9: binary back.
        let result = install_by(
            ApplyPlan::RenameAside,
            &exe,
            &new,
            &extras,
            &rename_on(&[1, 2, 3, 4, 5, 7, 9]),
        );
        assert!(matches!(result, Err(UpdateError::Io(_))), "{result:?}");
        assert!(dir.join(JOURNAL).exists());
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"new conpty.dll");
        // The next start puts the old bundle back and removes the journal.
        assert!(recover_update(&exe));
        assert_old_install(&dir, &exe);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn journal(dir: &Path, text: &str) {
        fs::write(dir.join(JOURNAL), text).unwrap();
    }

    fn sha(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    /// The journal line of a bundle file that existed, by its old and new contents.
    fn aside_line(name: &str, old: &[u8], new: &[u8]) -> String {
        format!("aside {name} {} {}\n", sha(old), sha(new))
    }

    #[test]
    fn a_held_update_lock_stops_the_swap() {
        let (dir, exe, new, extras) = bundle_setup("bundle-locked");
        let lock = UpdateLock::acquire(&dir).unwrap();
        assert!(lock.is_some());
        let result = install_by(ApplyPlan::RenameAside, &exe, &new, &extras, &rename_on(&[]));
        assert!(matches!(result, Err(UpdateError::Busy)), "{result:?}");
        drop(lock);
        assert_old_install(&dir, &exe);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_held_update_lock_postpones_recovery() {
        let (dir, exe, _new, _extras) = bundle_setup("bundle-locked-recovery");
        fs::write(dir.join("conpty.dll"), b"half new").unwrap();
        fs::write(dir.join("conpty.dll.old"), b"old conpty.dll").unwrap();
        journal(
            &dir,
            &aside_line("conpty.dll", b"old conpty.dll", b"half new"),
        );
        let lock = UpdateLock::acquire(&dir).unwrap();
        // Another DuskTerm is swapping: its files are left alone, and the next start retries.
        assert!(!recover_update(&exe));
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"half new");
        assert!(dir.join(JOURNAL).exists());
        drop(lock);
        assert!(recover_update(&exe));
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"old conpty.dll");
        // The lock file stays, empty: only the OS lock on it counts.
        assert_eq!(fs::metadata(dir.join(LOCK)).unwrap().len(), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_update_first_finishes_an_interrupted_swap() {
        let (dir, exe, new, extras) = bundle_setup("bundle-recover-first");
        fs::write(dir.join("conpty.dll"), b"half new").unwrap();
        fs::write(dir.join("conpty.dll.old"), b"old conpty.dll").unwrap();
        journal(
            &dir,
            &aside_line("conpty.dll", b"old conpty.dll", b"half new"),
        );
        install_by(ApplyPlan::RenameAside, &exe, &new, &extras, &|from, to| {
            fs::rename(from, to)
        })
        .unwrap();
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"new conpty.dll");
        // The copy the journal needed was put back, not deleted as a stale `.old`.
        assert_eq!(
            fs::read(dir.join("conpty.dll.old")).unwrap(),
            b"old conpty.dll"
        );
        assert!(!dir.join(JOURNAL).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_binary_only_update_also_finishes_an_interrupted_swap() {
        let (dir, exe, new) = setup("binary-recover-first", "duskterm.exe");
        fs::write(dir.join("conpty.dll"), b"half new").unwrap();
        fs::write(dir.join("conpty.dll.old"), b"old conpty.dll").unwrap();
        journal(
            &dir,
            &aside_line("conpty.dll", b"old conpty.dll", b"half new"),
        );
        apply_by(ApplyPlan::RenameAside, &exe, &new, &|from, to| {
            fs::rename(from, to)
        })
        .unwrap();
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"old conpty.dll");
        assert_eq!(fs::read(&exe).unwrap(), b"new binary");
        assert!(!dir.join(JOURNAL).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_update_refuses_to_start_while_recovery_cannot_finish() {
        let (dir, exe, new, extras) = bundle_setup("bundle-recover-stuck");
        // A directory cannot be renamed over the file: recovery cannot finish.
        fs::create_dir(dir.join("OpenConsole.exe.old")).unwrap();
        journal(
            &dir,
            &aside_line(
                "OpenConsole.exe",
                b"old OpenConsole.exe",
                b"new OpenConsole.exe",
            ),
        );
        for result in [
            install_by(ApplyPlan::RenameAside, &exe, &new, &extras, &rename_on(&[])),
            apply_by(ApplyPlan::RenameAside, &exe, &new, &rename_on(&[])),
        ] {
            assert!(
                matches!(result, Err(UpdateError::Interrupted)),
                "{result:?}"
            );
        }
        // Nothing the journal needs is deleted, and nothing was swapped.
        assert!(dir.join("OpenConsole.exe.old").is_dir());
        assert!(dir.join(JOURNAL).exists());
        assert_eq!(fs::read(&exe).unwrap(), b"old binary");
        assert_eq!(fs::read(dir.join("conpty.dll")).unwrap(), b"old conpty.dll");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cleanup_waits_for_the_lock() {
        let (dir, exe, _new, _extras) = bundle_setup("cleanup-locked");
        fs::write(old_path(&exe), b"old binary").unwrap();
        fs::write(dir.join("conpty.dll.old"), b"old conpty.dll").unwrap();
        let lock = UpdateLock::acquire(&dir).unwrap();
        // Another DuskTerm may be swapping: its `.old` copies are its rollback.
        cleanup_old(&exe);
        assert!(old_path(&exe).exists());
        assert!(dir.join("conpty.dll.old").exists());
        drop(lock);
        cleanup_old(&exe);
        assert!(!old_path(&exe).exists());
        assert!(!dir.join("conpty.dll.old").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_journal_holds_the_hashes_of_both_versions() {
        let (dir, exe, new, extras) = bundle_setup("bundle-journal-hashes");
        let journal = dir.join(JOURNAL);
        let first = std::cell::RefCell::new(None);
        install_by(ApplyPlan::RenameAside, &exe, &new, &extras, &|from, to| {
            first
                .borrow_mut()
                .get_or_insert_with(|| fs::read_to_string(&journal).unwrap());
            fs::rename(from, to)
        })
        .unwrap();
        let want = aside_line("conpty.dll", b"old conpty.dll", b"new conpty.dll")
            + &aside_line(
                "OpenConsole.exe",
                b"old OpenConsole.exe",
                b"new OpenConsole.exe",
            );
        assert_eq!(first.into_inner().unwrap(), want);
        fs::remove_dir_all(&dir).unwrap();
    }
}
