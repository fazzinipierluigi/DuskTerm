//! Installing a plugin from a git repository: nothing from the repository is built or run.
//!
//! [`prepare`] fetches one commit (HTTPS through `dt-git-fetch`, SSH through the system `git`
//! when present), reads `plugin.toml` and the component its `entry` names, writes them with
//! `install.toml` into `<root>/.staging-<random>/` and validates the result by loading it in the
//! WASM host. [`commit`] then moves it into place with one rename. A failure at any point leaves
//! `<root>` as it was: [`Candidate`] removes its staging directory when dropped.

use crate::{LoadedPlugin, Manifest, PluginError, PluginHost, parse_manifest};
use dt_git_fetch::{GitError, RefSpec, fetch};
use dt_http::Client;
use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The most a fetch may download, and the most a file read from the repository may hold.
pub const FETCH_LIMIT: u64 = 64 * 1024 * 1024;

/// The file `DuskTerm` writes about an installed plugin.
pub const INSTALL_FILE: &str = "install.toml";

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

/// Why an install failed.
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

/// A fetched and validated plugin waiting in its staging directory for [`commit`].
pub struct Candidate {
    pub manifest: Manifest,
    pub state: InstallState,
    staged: PathBuf,
}

impl Drop for Candidate {
    fn drop(&mut self) {
        if !self.staged.as_os_str().is_empty() {
            remove_tree(&self.staged);
        }
    }
}

/// A staging directory that is removed unless it is handed to a [`Candidate`].
struct Staging(PathBuf);

impl Staging {
    fn new(root: &Path) -> Result<Self, InstallError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(root).map_err(|error| io(&error))?;
        let mut last = None;
        for _ in 0..16 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.subsec_nanos());
            let count = COUNTER.fetch_add(1, Ordering::Relaxed);
            let name = format!(".staging-{:x}-{nanos:x}-{count:x}", std::process::id());
            let path = root.join(name);
            // `create_dir` fails on an existing name, so two installs never share one.
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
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
        }
    }
}

/// Removes a directory tree, clearing read-only flags (git writes packs read-only) if needed.
fn remove_tree(path: &Path) {
    if std::fs::remove_dir_all(path).is_ok() || !path.exists() {
        return;
    }
    clear_read_only(path);
    if let Err(error) = std::fs::remove_dir_all(path) {
        tracing::warn!(%error, path = %path.display(), "a plugin staging directory stays behind");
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
/// afterwards, so nothing stays at idle.
///
/// # Errors
/// [`InstallError::Fetch`] when the repository cannot be fetched or a file is missing,
/// [`InstallError::Plugin`] when the manifest or the component is not valid,
/// [`InstallError::NeedsHttps`] for an SSH URL without `git`, [`InstallError::Git`] when `git`
/// fails, [`InstallError::Exists`] when the id is already installed, [`InstallError::Io`] when
/// the staging directory cannot be written. `root` is left as it was in every case.
pub fn prepare(
    host: &PluginHost,
    client: &Client,
    root: &Path,
    url: &str,
    spec: &RefSpec,
) -> Result<Candidate, InstallError> {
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
            ssh::fetch_files(&git, url, spec, &staging.0, "ssh")?
        }
        Err(error) => return Err(error.into()),
    };
    if root.join(&files.manifest.id).exists() {
        return Err(InstallError::Exists(files.manifest.id));
    }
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
/// [`InstallError::Exists`] when `<root>/<id>` exists, [`InstallError::Io`] when the rename
/// fails. The staging directory is removed in both cases.
pub fn commit(mut candidate: Candidate, root: &Path) -> Result<PathBuf, InstallError> {
    let target = root.join(&candidate.manifest.id);
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(InstallError::Exists(candidate.manifest.id.clone()));
    }
    std::fs::rename(&candidate.staged, &target).map_err(|error| io(&error))?;
    candidate.staged = PathBuf::new();
    tracing::info!(plugin = %candidate.manifest.id, "plugin installed");
    Ok(target)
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
    use std::path::Path;
    use std::process::{Command, Stdio};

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

    fn run(mut command: Command) -> Result<Vec<u8>, InstallError> {
        let output = command
            .output()
            .map_err(|error| InstallError::Git(error.to_string()))?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(InstallError::Git(printable(&output.stderr)))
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
    pub(super) fn fetch_files(
        exe: &Path,
        url: &str,
        spec: &RefSpec,
        staging: &Path,
        protocol: &str,
    ) -> Result<Files, InstallError> {
        let mut list = git(exe, protocol);
        list.args(["ls-remote", "--", url]);
        let listed = String::from_utf8_lossy(&run(list)?).into_owned();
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
        run(init)?;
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
        run(fetch)?;
        let result = read_files(exe, protocol, &clone, reference);
        super::remove_tree(&clone);
        result
    }

    fn read_files(
        exe: &Path,
        protocol: &str,
        clone: &Path,
        reference: String,
    ) -> Result<Files, InstallError> {
        let in_clone = |args: &[&str]| {
            let mut command = git(exe, protocol);
            command.arg("-C").arg(clone).args(args);
            run(command)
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
        let files = ssh::fetch_files(&exe, &url, &RefSpec::LatestTag, &staging, "file").unwrap();
        assert_eq!(files.manifest.id, "hello");
        assert_eq!(files.reference, "refs/tags/0.1.0");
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
            ssh::fetch_files(&exe, &url, &RefSpec::LatestTag, &staging, "ssh"),
            Err(InstallError::Git(_))
        ));
        let _ = std::fs::remove_dir_all(&base);
    }
}
