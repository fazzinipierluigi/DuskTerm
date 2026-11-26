//! Installing, updating and removing a plugin from a git repository: nothing from the
//! repository is built or run.
//!
//! [`prepare`] fetches one commit (HTTPS through `dt-git-fetch`, SSH through the system `git`
//! when present), reads `plugin.toml` and the component its `entry` names, writes them with
//! `install.toml` into `<root>/.staging-<random>/` and validates the result by loading it in the
//! WASM host. [`commit`] then moves it into place with one rename. [`prepare_update`] and
//! [`commit_update`] do the same for a plugin already installed, keeping the old directory aside
//! as `<root>/.old-<random>` until the new one is in place. [`uninstall`] moves the directory
//! aside as `<root>/.trash-<random>`, then removes it. A failure at any point leaves `<root>` as it
//! was: [`Candidate`] removes its staging directory when dropped, an update interrupted between
//! its renames is put back by [`recover_interrupted`], and other leftovers of a crash are swept
//! an hour later by [`sweep_stale`].

use crate::{LoadedPlugin, Manifest, Permission, PluginError, PluginHost, parse_manifest};
use dt_git_fetch::fetch;
pub use dt_git_fetch::{GitError, RefSpec};
use dt_http::Client;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The most a fetch may download, and the most a file read from the repository may hold.
pub const FETCH_LIMIT: u64 = 64 * 1024 * 1024;

/// The file `DuskTerm` writes about an installed plugin.
pub const INSTALL_FILE: &str = "install.toml";

/// How old a `.staging-*`, `.old-*` or `.trash-*` entry must be before [`sweep_stale`] removes
/// it.
pub const STALE_AFTER: Duration = Duration::from_secs(3600);

/// An install or update being staged.
const STAGING_PREFIX: &str = ".staging-";
/// The previous version during an update: put back when its plugin directory is missing.
const OLD_PREFIX: &str = ".old-";
/// An uninstalled plugin being deleted: never put back.
const TRASH_PREFIX: &str = ".trash-";

/// What the installer learned at install time, in `<root>/<id>/install.toml`. It is the only
/// file `DuskTerm` writes about a plugin; a stable layout, a change needs a migration.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct InstallState {
    /// The repository URL as the user gave it.
    pub url: String,
    /// The resolved ref, such as `refs/tags/1.2.0`, `refs/heads/main`, `HEAD`, or a commit id.
    pub reference: String,
    /// The installed commit, 40 lowercase hexadecimal characters.
    pub commit: String,
    /// Seconds since the Unix epoch.
    pub installed_at: u64,
}

/// Why an install, update or uninstall failed. The messages are English; the app translates
/// each variant where it shows it.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error(transparent)]
    Fetch(#[from] GitError),
    #[error(transparent)]
    Plugin(#[from] PluginError),
    /// An SSH URL on a machine without `git`.
    #[error("Use the repository's HTTPS URL")]
    NeedsHttps,
    #[error("git failed: {0}")]
    Git(String),
    #[error("a plugin with the id {0} is already installed")]
    Exists(String),
    #[error("the plugin cannot be written: {0}")]
    Io(String),
    /// Update or uninstall of an id that has no directory under the plugins directory.
    #[error("the plugin {0} is not installed")]
    NotInstalled(String),
    /// Update of a plugin without `install.toml`, such as one copied by hand.
    #[error("the plugin {0} was not installed from a repository")]
    NoSource(String),
    /// The repository now holds a plugin with another id.
    #[error("the repository now holds the plugin {0}")]
    IdChanged(String),
    /// Uninstall removed the plugin but not its data, which stays at this path.
    #[error("the plugin's data stays at {0}")]
    DataStays(String),
}

fn io(error: &std::io::Error) -> InstallError {
    InstallError::Io(error.to_string())
}

/// Reads `dir/install.toml`; `None` for a plugin copied by hand or a file that is not valid.
#[must_use]
pub fn read_install_state(dir: &Path) -> Option<InstallState> {
    let text = std::fs::read_to_string(dir.join(INSTALL_FILE)).ok()?;
    toml::from_str(&text).ok()
}

/// The staging and `.old-` directories this process is using, which [`sweep_stale`] never
/// touches however old they are.
static LIVE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn set_live(path: &Path, live: bool) {
    let mut paths = LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if live {
        paths.push(path.to_path_buf());
    } else {
        paths.retain(|other| other != path);
    }
}

fn is_live(path: &Path) -> bool {
    LIVE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|other| other == path)
}

/// A name unique to this process and call: `<pid>-<secs>-<nanos>-<count>`, hexadecimal. The
/// process id comes first so [`sweep_stale`] can tell whether its owner still runs, and the
/// creation time second, since a rename keeps a directory's old modification time.
fn unique() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "{:x}-{:x}-{:x}-{count:x}",
        std::process::id(),
        now.as_secs(),
        now.subsec_nanos()
    )
}

/// When the leftover named `<pid>-<secs>-...` (the part after its prefix) was made: the time in
/// its name, else the entry's modification time (a name from an older build).
fn made_at(rest: &str, entry: &std::fs::DirEntry) -> Option<SystemTime> {
    rest.split('-')
        .nth(1)
        .and_then(|secs| u64::from_str_radix(secs, 16).ok())
        .map(|secs| UNIX_EPOCH + Duration::from_secs(secs))
        .or_else(|| {
            entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
        })
}

/// A fetched and validated plugin waiting in its staging directory for [`commit`] or
/// [`commit_update`].
pub struct Candidate {
    pub manifest: Manifest,
    pub state: InstallState,
    staged: PathBuf,
}

impl Candidate {
    /// The staging directory. For tests.
    #[doc(hidden)]
    #[must_use]
    pub fn staged_path(&self) -> &Path {
        &self.staged
    }

    /// Hands the staging directory over: it is no longer removed when the candidate drops.
    fn release(&mut self) {
        set_live(&self.staged, false);
        self.staged = PathBuf::new();
    }
}

impl Drop for Candidate {
    fn drop(&mut self) {
        if !self.staged.as_os_str().is_empty() {
            remove_tree(&self.staged);
            set_live(&self.staged, false);
        }
    }
}

/// A staging directory that is removed unless it is handed to a [`Candidate`].
struct Staging(PathBuf);

impl Staging {
    fn new(root: &Path) -> Result<Self, InstallError> {
        std::fs::create_dir_all(root).map_err(|error| io(&error))?;
        let mut last = None;
        for _ in 0..16 {
            let path = root.join(format!("{STAGING_PREFIX}{}", unique()));
            // `create_dir` fails on an existing name, so two installs never share one.
            match std::fs::create_dir(&path) {
                Ok(()) => {
                    set_live(&path, true);
                    return Ok(Self(path));
                }
                Err(error) => last = Some(error),
            }
        }
        Err(last.map_or_else(
            || InstallError::Io("no staging directory".into()),
            |e| io(&e),
        ))
    }

    fn into_path(mut self) -> PathBuf {
        std::mem::take(&mut self.0)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            remove_tree(&self.0);
            set_live(&self.0, false);
        }
    }
}

/// Removes a directory tree, clearing read-only flags (git writes packs read-only) if needed.
/// Returns whether the path is gone.
fn remove_tree(path: &Path) -> bool {
    #[cfg(test)]
    if tests::FAIL_REMOVE.with(std::cell::Cell::get) {
        return false;
    }
    if std::fs::remove_dir_all(path).is_ok() || std::fs::symlink_metadata(path).is_err() {
        return true;
    }
    clear_read_only(path);
    match std::fs::remove_dir_all(path) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "a plugin directory stays behind");
            false
        }
    }
}

fn clear_read_only(path: &Path) {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return;
    };
    if metadata.is_symlink() {
        return;
    }
    let mut permissions = metadata.permissions();
    if permissions.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(path, permissions);
    }
    if metadata.is_dir()
        && let Ok(entries) = std::fs::read_dir(path)
    {
        for entry in entries.flatten() {
            clear_read_only(&entry.path());
        }
    }
}

/// Renames `from` to `to` only if `to` does not exist; an existing `to`, even an empty
/// directory, fails with [`std::io::ErrorKind::AlreadyExists`] and is left as it was.
///
/// On Unix a rename replaces an empty directory, so `to` is first claimed with `create_dir`,
/// which fails on any existing name, and the rename then replaces only that claim. On Windows a
/// rename onto an existing directory fails with `PermissionDenied`, reported here as
/// `AlreadyExists`, but one onto a file replaces it: the check before the rename refuses that,
/// leaving only the moment between the check and the rename open.
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::create_dir(to)?;
        std::fs::rename(from, to).inspect_err(|_| {
            // Only the empty claim: something another process put there is never removed.
            let _ = std::fs::remove_dir(to);
        })
    }
    #[cfg(not(unix))]
    {
        let exists = || std::fs::symlink_metadata(to).is_ok();
        if exists() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(from, to).map_err(|error| {
            if error.kind() == std::io::ErrorKind::PermissionDenied && exists() {
                std::io::ErrorKind::AlreadyExists.into()
            } else {
                error
            }
        })
    }
}

/// A plugin directory's name as the user may pass it: one plain path segment that is not
/// hidden, so nothing outside `root` and no installer leftover is ever touched.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':', '\0'])
        && Path::new(name).components().count() == 1
}

/// Puts back the previous version of an update that stopped between its two renames (a crash,
/// a power cut): a `.old-*` directory whose `plugin.toml` reads and whose `<root>/<id>` is
/// missing is renamed to `<root>/<id>`. One this process still uses, or (on Linux) whose owning
/// process still runs, is left alone. Run when the plugins are listed and before every sweep.
pub fn recover_interrupted(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    // The newest previous version of each id, by the time in its name.
    let mut newest: BTreeMap<String, ((u64, u64, u64), PathBuf)> = BTreeMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(OLD_PREFIX) else {
            continue;
        };
        let path = entry.path();
        if is_live(&path) || owner_runs(rest) {
            continue;
        }
        let Ok(manifest) = crate::read_manifest(&path) else {
            continue;
        };
        if std::fs::symlink_metadata(root.join(&manifest.id)).is_ok() {
            continue;
        }
        let key = name_time(rest);
        if newest.get(&manifest.id).is_none_or(|(best, _)| key > *best) {
            newest.insert(manifest.id, (key, path));
        }
    }
    for (id, (_, path)) in newest {
        match rename_new(&path, &root.join(&id)) {
            Ok(()) => {
                tracing::warn!(plugin = %id, "put back the version an interrupted update left aside");
            }
            Err(error) => {
                tracing::warn!(plugin = %id, %error, "an interrupted update cannot be put back");
            }
        }
    }
}

/// The `(secs, nanos, count)` of a leftover name's `<pid>-<secs>-<nanos>-<count>`; zero for a
/// part that does not parse.
fn name_time(rest: &str) -> (u64, u64, u64) {
    let mut parts = rest
        .split('-')
        .skip(1)
        .map(|part| u64::from_str_radix(part, 16).unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// Moves `path` to `<root>/.trash-<random>` and deletes it there. The rename, which usually
/// succeeds when a deletion does not (a virus scanner holding a file), makes sure the directory
/// is never taken for an interrupted update. Returns whether it is gone or at least trashed.
fn discard(root: &Path, path: &Path) -> bool {
    let trash = root.join(format!("{TRASH_PREFIX}{}", unique()));
    set_live(&trash, true);
    let gone = match rename_new(path, &trash) {
        Ok(()) => {
            if !remove_tree(&trash) {
                tracing::warn!(path = %trash.display(), "a removed plugin version stays until the next install");
            }
            true
        }
        Err(_) => remove_tree(path),
    };
    set_live(&trash, false);
    gone
}

/// Removes installer leftovers of `root` made more than [`STALE_AFTER`] before `now`: staging
/// directories, uninstalled plugins (`.trash-*`), and previous versions (`.old-*`) whose plugin
/// is installed again; an interrupted update is first put back by [`recover_interrupted`]. The
/// age comes from the time in the name, since a rename keeps the old modification time. One this
/// process still uses is never touched, nor (on Linux) one whose owning process still runs. Run
/// at every install and update.
pub fn sweep_stale(root: &Path, now: SystemTime) {
    recover_interrupted(root);
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = [STAGING_PREFIX, OLD_PREFIX, TRASH_PREFIX]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix))
        else {
            continue;
        };
        let path = entry.path();
        let old = made_at(rest, &entry)
            .and_then(|made| now.duration_since(made).ok())
            .is_some_and(|age| age > STALE_AFTER);
        if !old || is_live(&path) || owner_runs(rest) {
            continue;
        }
        // A previous version whose plugin is missing was not put back: never delete it.
        if name.starts_with(OLD_PREFIX)
            && crate::read_manifest(&path)
                .is_ok_and(|manifest| std::fs::symlink_metadata(root.join(manifest.id)).is_err())
        {
            continue;
        }
        let removed = if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_tree(&path)
        } else {
            std::fs::remove_file(&path).is_ok()
        };
        if removed {
            tracing::info!(entry = %name, "removed a stale plugin install leftover");
        }
    }
}

/// Whether the process whose id starts `rest` (`<pid hex>-...`) is another one that still runs.
fn owner_runs(rest: &str) -> bool {
    let Some(pid) = rest
        .split('-')
        .next()
        .and_then(|pid| u32::from_str_radix(pid, 16).ok())
    else {
        return false;
    };
    pid != std::process::id()
        && cfg!(target_os = "linux")
        && Path::new(&format!("/proc/{pid}")).exists()
}

/// The two files read from the repository and where they came from.
struct Files {
    manifest_text: String,
    manifest: Manifest,
    component: Vec<u8>,
    reference: String,
    commit: String,
}

/// Fetches the plugin at `url` and `spec`, stages it under `root` and validates it by loading it
/// in `host`. Blocking: run it off the UI thread. The caller creates `host` for this and drops it
/// afterwards, so nothing stays at idle. A `client` made with [`Client::with_cancel`] stops the
/// fetch, over HTTPS or SSH, once its flag is set.
///
/// # Errors
/// [`InstallError::Fetch`] when the repository cannot be fetched, a file is missing or the fetch
/// was cancelled ([`GitError::Cancelled`]), [`InstallError::Plugin`] when the manifest or the
/// component is not valid, [`InstallError::NeedsHttps`] for an SSH URL without `git`,
/// [`InstallError::Git`] when `git` fails, [`InstallError::Exists`] when the id is already
/// installed, [`InstallError::Io`] when the staging directory cannot be written. `root` is left
/// as it was in every case.
pub fn prepare(
    host: &PluginHost,
    client: &Client,
    root: &Path,
    url: &str,
    spec: &RefSpec,
) -> Result<Candidate, InstallError> {
    stage(host, client, root, url, spec, |manifest| {
        if std::fs::symlink_metadata(root.join(&manifest.id)).is_ok() {
            return Err(InstallError::Exists(manifest.id.clone()));
        }
        Ok(())
    })
}

/// Fetches a newer version of the installed plugin `id` from the URL in its `install.toml`: the
/// same branch when a branch was installed, else the latest `X.Y.Z` tag (or `HEAD`). The result
/// may be the commit already installed; compare `state.commit`. Blocking, as [`prepare`].
///
/// # Errors
/// [`InstallError::NotInstalled`] without `<root>/<id>`, [`InstallError::NoSource`] without a
/// valid `install.toml`, [`InstallError::IdChanged`] when the repository now holds another id,
/// and the errors of [`prepare`]. The installed version is never touched.
pub fn prepare_update(
    host: &PluginHost,
    client: &Client,
    root: &Path,
    id: &str,
) -> Result<Candidate, InstallError> {
    let dir = root.join(id);
    if !plain_name(id) || !dir.is_dir() {
        return Err(InstallError::NotInstalled(id.to_owned()));
    }
    let state = read_install_state(&dir).ok_or_else(|| InstallError::NoSource(id.to_owned()))?;
    let spec = state
        .reference
        .strip_prefix("refs/heads/")
        .map_or(RefSpec::LatestTag, |branch| {
            RefSpec::Named(branch.to_owned())
        });
    stage(host, client, root, &state.url, &spec, |manifest| {
        if manifest.id == id {
            Ok(())
        } else {
            Err(InstallError::IdChanged(manifest.id.clone()))
        }
    })
}

fn stage(
    host: &PluginHost,
    client: &Client,
    root: &Path,
    url: &str,
    spec: &RefSpec,
    check: impl FnOnce(&Manifest) -> Result<(), InstallError>,
) -> Result<Candidate, InstallError> {
    sweep_stale(root, SystemTime::now());
    let staging = Staging::new(root)?;
    let files = match fetch(client, url, spec, FETCH_LIMIT) {
        Ok(fetched) => {
            let manifest_text = text(fetched.file("plugin.toml")?)?;
            let manifest = parse_manifest(&manifest_text)?;
            let component = fetched.file(&manifest.entry)?;
            Files {
                manifest_text,
                manifest,
                component,
                reference: fetched.reference().to_owned(),
                commit: hex(&fetched.commit()),
            }
        }
        Err(GitError::SshUrl) => {
            let git = find_git(std::env::var_os("PATH")).ok_or(InstallError::NeedsHttps)?;
            ssh::fetch_files(&git, url, spec, &staging.0, "ssh", &|| client.cancelled())?
        }
        Err(error) => return Err(error.into()),
    };
    check(&files.manifest)?;
    let state = InstallState {
        url: url.to_owned(),
        reference: files.reference,
        commit: files.commit,
        installed_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs()),
    };
    let state_text =
        toml::to_string(&state).map_err(|error| InstallError::Io(error.to_string()))?;
    write_file(
        &staging.0.join("plugin.toml"),
        files.manifest_text.as_bytes(),
    )?;
    let entry = staging.0.join(&files.manifest.entry);
    if let Some(parent) = entry.parent() {
        std::fs::create_dir_all(parent).map_err(|error| io(&error))?;
    }
    write_file(&entry, &files.component)?;
    write_file(&staging.0.join(INSTALL_FILE), state_text.as_bytes())?;
    // The staged directory must load as it will after the rename; the instance is dropped here.
    drop(LoadedPlugin::load(host, &staging.0, &[])?);
    Ok(Candidate {
        manifest: files.manifest,
        state,
        staged: staging.into_path(),
    })
}

/// Moves a prepared plugin to `<root>/<id>` with one rename and returns that directory.
///
/// # Errors
/// [`InstallError::Exists`] when `<root>/<id>` exists, even as an empty directory made since
/// [`prepare`] checked, [`InstallError::Io`] when the rename fails. The staging directory is
/// removed in both cases and `<root>/<id>` is left as it was.
pub fn commit(mut candidate: Candidate, root: &Path) -> Result<PathBuf, InstallError> {
    let target = root.join(&candidate.manifest.id);
    match rename_new(&candidate.staged, &target) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(InstallError::Exists(candidate.manifest.id.clone()));
        }
        Err(error) => return Err(io(&error)),
    }
    candidate.release();
    tracing::info!(plugin = %candidate.manifest.id, "plugin installed");
    Ok(target)
}

/// The permissions `new` asks for that `old` did not, and those it no longer asks for.
#[must_use]
pub fn permission_changes(old: &Manifest, new: &Manifest) -> (Vec<Permission>, Vec<Permission>) {
    let added = new
        .permissions
        .iter()
        .filter(|permission| !old.permissions.contains(permission))
        .copied()
        .collect();
    let removed = old
        .permissions
        .iter()
        .filter(|permission| !new.permissions.contains(permission))
        .copied()
        .collect();
    (added, removed)
}

/// Replaces the installed `<root>/<id>` with a candidate from [`prepare_update`]: the old
/// directory is renamed to `<root>/.old-<random>`, the staged one into place, then the old one
/// is removed. When the second rename fails the old directory is renamed back.
///
/// # Errors
/// [`InstallError::NotInstalled`] when `<root>/<id>` is gone, [`InstallError::Io`] when a rename
/// fails. The installed version is then the old one, unless renaming it back also failed: the
/// message then names the directory that holds it.
pub fn commit_update(mut candidate: Candidate, root: &Path) -> Result<(), InstallError> {
    let id = candidate.manifest.id.clone();
    let target = root.join(&id);
    if !target.is_dir() {
        return Err(InstallError::NotInstalled(id));
    }
    let old = root.join(format!("{OLD_PREFIX}{}", unique()));
    set_live(&old, true);
    let result = replace(&candidate.staged, &target, &old);
    match &result {
        Ok(()) => {
            candidate.release();
            if !discard(root, &old) {
                tracing::warn!(plugin = %id, "the previous version stays until the next install");
            }
            tracing::info!(plugin = %id, version = %candidate.manifest.version, "plugin updated");
        }
        Err(error) => tracing::warn!(plugin = %id, %error, "plugin update failed"),
    }
    set_live(&old, false);
    result
}

fn replace(staged: &Path, target: &Path, old: &Path) -> Result<(), InstallError> {
    rename_new(target, old).map_err(|error| io(&error))?;
    let Err(error) = rename_new(staged, target) else {
        return Ok(());
    };
    match std::fs::rename(old, target) {
        Ok(()) => Err(io(&error)),
        Err(back) => {
            tracing::error!(%back, old = %old.display(), "the previous plugin version could not be put back");
            Err(InstallError::Io(format!(
                "{error}; the previous version is in {}",
                old.display()
            )))
        }
    }
}

/// Removes the installed plugin `<root>/<id>`: renamed aside first, so the plugin is gone at
/// once, then deleted. With `remove_data` also `<data_dir>/<id>`, the plugin's own data, which
/// otherwise stays for a later install. The user's config entries go with [`forget`].
///
/// # Errors
/// [`InstallError::NotInstalled`] when `id` is not one plain directory name under `root`,
/// [`InstallError::Io`] when the directory cannot be moved (nothing changed),
/// [`InstallError::DataStays`] when the plugin is gone but its data cannot be removed: the
/// caller still forgets the plugin's config entries.
pub fn uninstall(
    root: &Path,
    data_dir: &Path,
    id: &str,
    remove_data: bool,
) -> Result<(), InstallError> {
    let dir = root.join(id);
    if !plain_name(id) || std::fs::symlink_metadata(&dir).is_err() {
        return Err(InstallError::NotInstalled(id.to_owned()));
    }
    let trash = root.join(format!("{TRASH_PREFIX}{}", unique()));
    set_live(&trash, true);
    let moved = rename_new(&dir, &trash);
    if moved.is_ok() && !remove_tree(&trash) {
        tracing::warn!(plugin = %id, "the removed plugin's files stay until the next install");
    }
    set_live(&trash, false);
    moved.map_err(|error| io(&error))?;
    // A previous version an update could not delete must not come back as an interrupted one.
    discard_previous(root, id);
    tracing::info!(plugin = %id, "plugin uninstalled");
    let data = data_dir.join(id);
    if remove_data && std::fs::symlink_metadata(&data).is_ok() {
        clear_read_only(&data);
        if let Err(error) = std::fs::remove_dir_all(&data) {
            tracing::warn!(plugin = %id, %error, "the plugin's data stays");
            return Err(InstallError::DataStays(data.display().to_string()));
        }
    }
    Ok(())
}

/// Discards every `.old-*` of `root` that holds the plugin `id`.
fn discard_previous(root: &Path, id: &str) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let previous = entry.file_name().to_string_lossy().starts_with(OLD_PREFIX)
            && !is_live(&path)
            && crate::read_manifest(&path).is_ok_and(|manifest| manifest.id == id);
        if previous && !discard(root, &path) {
            tracing::warn!(plugin = %id, "a previous version of the removed plugin stays");
        }
    }
}

/// Drops the user's config entries of the plugin `id`: `[modules] "plugin:<id>"` and
/// `[module_settings."plugin:<id>"]`, with its granted permissions.
pub fn forget(
    modules: &mut BTreeMap<String, bool>,
    module_settings: &mut BTreeMap<String, toml::Table>,
    id: &str,
) {
    let key = format!("plugin:{id}");
    modules.remove(&key);
    module_settings.remove(&key);
}

fn text(bytes: Vec<u8>) -> Result<String, InstallError> {
    String::from_utf8(bytes)
        .map_err(|_| PluginError::Manifest("plugin.toml is not UTF-8".into()).into())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), InstallError> {
    let mut file = std::fs::File::create_new(path).map_err(|error| io(&error))?;
    file.write_all(bytes).map_err(|error| io(&error))?;
    file.sync_all().map_err(|error| io(&error))
}

fn hex(id: &[u8; 20]) -> String {
    use std::fmt::Write as _;
    id.iter().fold(String::with_capacity(40), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// The `git` executable on `path` (a `PATH` value), if any.
fn find_git(path: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    std::env::split_paths(&path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// SSH repositories through the system `git`, which handles keys, agents and `~/.ssh/config`.
mod ssh {
    use super::{Files, InstallError, text};
    use crate::parse_manifest;
    use dt_git_fetch::{GitError, RefSpec};
    use std::io::Read;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// Answers true once the user cancelled.
    pub(super) type Cancelled<'a> = &'a dyn Fn() -> bool;

    const NULL: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

    /// A `git` command that ignores the system and global git configuration, runs no hooks,
    /// never prompts, and speaks only `protocol`.
    fn git(git: &Path, protocol: &str) -> Command {
        let mut command = Command::new(git);
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_CONFIG",
            "GIT_CONFIG_PARAMETERS",
            "GIT_CONFIG_COUNT",
            "GIT_EXEC_PATH",
            "GIT_TEMPLATE_DIR",
        ] {
            command.env_remove(key);
        }
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", NULL)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", protocol)
            .env("GIT_ASKPASS", "")
            .args(["-c", &format!("core.hooksPath={NULL}")])
            .args(["-c", "core.fsmonitor=false"])
            // `GIT_SSH_COMMAND` from the environment still wins over this.
            .args(["-c", "core.sshCommand=ssh -o BatchMode=yes"])
            .stdin(Stdio::null());
        command
    }

    /// Runs `command` and returns its output, or kills it as soon as `cancelled` answers true.
    fn run(mut command: Command, cancelled: Cancelled) -> Result<Vec<u8>, InstallError> {
        let failed = |error: std::io::Error| InstallError::Git(error.to_string());
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        // Both pipes are drained while git runs, so a large blob never blocks it.
        let drain = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let stdout = drain(
            child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        );
        let stderr = drain(
            child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        );
        let status = loop {
            if cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                // The drain threads end when the pipes close; nothing waits for them.
                return Err(GitError::Cancelled.into());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(failed(error));
                }
            }
        };
        let out = stdout.join().unwrap_or_default();
        let err = stderr.join().unwrap_or_default();
        if status.success() {
            Ok(out)
        } else {
            Err(InstallError::Git(printable(&err)))
        }
    }

    /// The last line of `git`'s error output, printable ASCII only, at most 200 characters.
    fn printable(bytes: &[u8]) -> String {
        let text = String::from_utf8_lossy(bytes);
        let line = text
            .lines()
            .rfind(|line| !line.trim().is_empty())
            .unwrap_or("");
        line.chars()
            .filter(|c| c.is_ascii_graphic() || *c == ' ')
            .take(200)
            .collect()
    }

    /// Fetches `spec` from `url` at depth 1 into `<staging>/.clone`, reads the two files, then
    /// removes the clone. Nothing is checked out, so no filter or hook from the repository runs.
    /// A clone that cannot be removed fails the install: the plugin directory holds only the
    /// documented files.
    pub(super) fn fetch_files(
        exe: &Path,
        url: &str,
        spec: &RefSpec,
        staging: &Path,
        protocol: &str,
        cancelled: Cancelled,
    ) -> Result<Files, InstallError> {
        let mut list = git(exe, protocol);
        list.args(["ls-remote", "--", url]);
        let listed = String::from_utf8_lossy(&run(list, cancelled)?).into_owned();
        let refs: Vec<&str> = listed
            .lines()
            .filter_map(|line| line.split_once('\t').map(|(_, name)| name))
            .filter(|name| !name.ends_with("^{}"))
            .collect();
        let reference = resolve(spec, &refs)?;

        let clone = staging.join(".clone");
        let mut init = git(exe, protocol);
        init.args(["init", "-q", "--bare", "--template="])
            .arg(&clone);
        run(init, cancelled)?;
        let mut fetch = git(exe, protocol);
        fetch.arg("-C").arg(&clone).args([
            "fetch",
            "-q",
            "--depth",
            "1",
            "--no-tags",
            "--",
            url,
            &reference,
        ]);
        run(fetch, cancelled)?;
        let result = read_files(exe, protocol, &clone, reference, cancelled);
        if !super::remove_tree(&clone) {
            return Err(InstallError::Io(
                "the temporary clone cannot be removed".into(),
            ));
        }
        result
    }

    fn read_files(
        exe: &Path,
        protocol: &str,
        clone: &Path,
        reference: String,
        cancelled: Cancelled,
    ) -> Result<Files, InstallError> {
        let in_clone = |args: &[&str]| {
            let mut command = git(exe, protocol);
            command.arg("-C").arg(clone).args(args);
            run(command, cancelled)
        };
        let commit = String::from_utf8_lossy(&in_clone(&[
            "rev-parse",
            "--verify",
            "-q",
            "FETCH_HEAD^{commit}",
        ])?)
        .trim()
        .to_owned();
        if commit.len() != 40 || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(InstallError::Git("no commit was fetched".into()));
        }
        let blob = |path: &str| -> Result<Vec<u8>, InstallError> {
            let object = format!("{commit}:{path}");
            let missing = || InstallError::Fetch(GitError::MissingFile(path.to_owned()));
            let kind = in_clone(&["cat-file", "-t", &object]).map_err(|_| missing())?;
            if kind.trim_ascii() != b"blob" {
                return Err(missing());
            }
            let size = in_clone(&["cat-file", "-s", &object])?;
            let size: u64 = String::from_utf8_lossy(&size)
                .trim()
                .parse()
                .unwrap_or(u64::MAX);
            if size > super::FETCH_LIMIT {
                return Err(GitError::TooLarge.into());
            }
            in_clone(&["cat-file", "blob", &object])
        };
        let manifest_text = text(blob("plugin.toml")?)?;
        let manifest = parse_manifest(&manifest_text)?;
        let component = blob(&manifest.entry)?;
        Ok(Files {
            manifest_text,
            manifest,
            component,
            reference,
            commit: commit.to_ascii_lowercase(),
        })
    }

    /// The ref to fetch, with the same rules as `dt-git-fetch`: the highest `X.Y.Z` tag (an
    /// optional `v`) else `HEAD`; a branch, then a tag, of that name; or a full commit id.
    fn resolve(spec: &RefSpec, refs: &[&str]) -> Result<String, InstallError> {
        match spec {
            RefSpec::LatestTag => Ok(refs
                .iter()
                .filter_map(|name| {
                    let tag = name.strip_prefix("refs/tags/")?;
                    let version = crate::version(tag.strip_prefix('v').unwrap_or(tag))?;
                    Some(((version, !tag.starts_with('v')), *name))
                })
                .max_by_key(|(key, _)| *key)
                .map_or("HEAD", |(_, name)| name)
                .to_owned()),
            RefSpec::Named(name) => {
                if name.len() == 40 && name.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Ok(name.to_ascii_lowercase());
                }
                let candidates = if name == "HEAD" || name.starts_with("refs/") {
                    vec![name.clone()]
                } else {
                    vec![format!("refs/heads/{name}"), format!("refs/tags/{name}")]
                };
                candidates
                    .into_iter()
                    .find(|candidate| refs.contains(&candidate.as_str()))
                    .ok_or_else(|| GitError::RefNotFound(name.clone()).into())
            }
        }
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    mod tests {
        use super::resolve;
        use dt_git_fetch::RefSpec;

        #[test]
        fn resolves_like_the_http_client() {
            let refs = [
                "HEAD",
                "refs/heads/main",
                "refs/tags/0.2.0",
                "refs/tags/v0.10.0",
                "refs/tags/nightly",
            ];
            assert_eq!(
                resolve(&RefSpec::LatestTag, &refs).unwrap(),
                "refs/tags/v0.10.0"
            );
            assert_eq!(resolve(&RefSpec::LatestTag, &["HEAD"]).unwrap(), "HEAD");
            assert_eq!(
                resolve(&RefSpec::Named("main".into()), &refs).unwrap(),
                "refs/heads/main"
            );
            assert_eq!(
                resolve(&RefSpec::Named("0.2.0".into()), &refs).unwrap(),
                "refs/tags/0.2.0"
            );
            assert!(resolve(&RefSpec::Named("nope".into()), &refs).is_err());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    thread_local! {
        /// Makes every `remove_tree` on this thread fail, as a virus scanner holding a file.
        pub(super) static FAIL_REMOVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn manifest_text(version: &str) -> String {
        format!("id = \"hello\"\nname = \"Hello\"\nversion = \"{version}\"\n")
    }

    fn fresh(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("dt-install-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn names(root: &Path, prefix: &str) -> usize {
        std::fs::read_dir(root)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
            .count()
    }

    /// An update whose old copy cannot be deleted leaves it as trash, never as a previous
    /// version, so an uninstall afterwards is final.
    #[test]
    fn undeletable_old_version_never_comes_back() {
        let root = fresh("undeletable");
        std::fs::create_dir(root.join("hello")).unwrap();
        std::fs::write(root.join("hello/plugin.toml"), manifest_text("0.1.0")).unwrap();
        let staged = root.join(".staging-zz-update");
        std::fs::create_dir(&staged).unwrap();
        std::fs::write(staged.join("plugin.toml"), manifest_text("0.2.0")).unwrap();
        let candidate = Candidate {
            manifest: parse_manifest(&manifest_text("0.2.0")).unwrap(),
            state: InstallState {
                url: String::new(),
                reference: String::new(),
                commit: String::new(),
                installed_at: 0,
            },
            staged,
        };
        FAIL_REMOVE.with(|fail| fail.set(true));
        commit_update(candidate, &root).unwrap();
        FAIL_REMOVE.with(|fail| fail.set(false));
        assert_eq!(names(&root, OLD_PREFIX), 0);
        assert_eq!(names(&root, TRASH_PREFIX), 1);
        assert_eq!(
            crate::read_manifest(&root.join("hello")).unwrap().version,
            "0.2.0"
        );
        // An old copy left by an older build is discarded by the uninstall too.
        let older = root.join(".old-zz-1-0-0");
        std::fs::create_dir(&older).unwrap();
        std::fs::write(older.join("plugin.toml"), manifest_text("0.0.1")).unwrap();
        uninstall(&root, &root.join("data"), "hello", false).unwrap();
        recover_interrupted(&root);
        assert_eq!(crate::installed(&root), Vec::<PathBuf>::new());
        assert_eq!(names(&root, OLD_PREFIX), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_newest_previous_version_is_put_back() {
        let root = fresh("newest");
        for (name, version) in [
            (".old-zz-5-0-0", "0.2.0"),
            (".old-zz-1-0-0", "0.1.0"),
            (".old-zz-5-1-0", "0.3.0"),
        ] {
            std::fs::create_dir(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("plugin.toml"), manifest_text(version)).unwrap();
        }
        recover_interrupted(&root);
        assert_eq!(
            crate::read_manifest(&root.join("hello")).unwrap().version,
            "0.3.0"
        );
        assert_eq!(names(&root, OLD_PREFIX), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn git_is_looked_up_on_the_given_path_only() {
        assert_eq!(find_git(None), None);
        let empty = std::env::temp_dir().join(format!("dt-no-git-{}", std::process::id()));
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(find_git(Some(empty.clone().into_os_string())), None);
        let _ = std::fs::remove_dir(&empty);
        // A relative `PATH` entry is never used.
        assert_eq!(find_git(Some(".".into())), None);
    }

    /// The SSH path end to end, over git's `file` protocol so no SSH server is needed.
    #[test]
    fn the_git_path_reads_both_files() {
        let Some(exe) = find_git(std::env::var_os("PATH")) else {
            eprintln!("skipped: `git` is not installed");
            return;
        };
        let base = std::env::temp_dir().join(format!("dt-wasm-host-ssh-{}", std::process::id()));
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let status = std::process::Command::new("sh")
            .arg(fixtures.join("make_plugin_repos.sh"))
            .arg(base.join("fx"))
            .arg(fixtures.join("hello.wasm"))
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let staging = base.join("staging");
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).unwrap();
        let url = format!("file://{}", base.join("fx/repos/hello.git").display());
        let files =
            ssh::fetch_files(&exe, &url, &RefSpec::LatestTag, &staging, "file", &|| false).unwrap();
        assert_eq!(files.manifest.id, "hello");
        assert_eq!(files.reference, "refs/tags/0.2.0");
        assert_eq!(files.commit.len(), 40);
        assert_eq!(
            files.component,
            std::fs::read(fixtures.join("hello.wasm")).unwrap()
        );
        assert_eq!(
            std::fs::read_dir(&staging).unwrap().count(),
            0,
            "clone removed"
        );
        // The same URL with only `ssh` allowed is refused by git itself.
        assert!(matches!(
            ssh::fetch_files(&exe, &url, &RefSpec::LatestTag, &staging, "ssh", &|| false),
            Err(InstallError::Git(_))
        ));
        // A cancelled fetch stops git and leaves no clone.
        assert!(matches!(
            ssh::fetch_files(&exe, &url, &RefSpec::LatestTag, &staging, "file", &|| true),
            Err(InstallError::Fetch(GitError::Cancelled))
        ));
        let _ = std::fs::remove_dir_all(&base);
    }
}
