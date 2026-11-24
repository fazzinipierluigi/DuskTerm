//! `DuskTerm` sftp module: file transfer over an authenticated SSH connection.

use dt_core::files::safe_file_name;
use dt_mod_ssh::{KnownHosts, SshConfig, SshConnection, SshError, SshStream, open_subsystem};
use russh_sftp::client::SftpSession;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CHUNK: usize = 64 * 1024;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Transfer failure.
#[derive(Debug, Error)]
pub enum SftpError {
    #[error(transparent)]
    Ssh(#[from] SshError),
    #[error("SFTP failed: {0}")]
    Protocol(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0} already exists")]
    Exists(PathBuf),
    #[error("{0} already exists on the server")]
    RemoteExists(String),
    #[error("the file name is not safe")]
    UnsafeName,
    #[error("the transfer was cancelled")]
    Cancelled,
}

/// Progress of a transfer, shared with the UI. Cancelling stops it at the next chunk.
#[derive(Debug, Default)]
pub struct Transfer {
    done: AtomicU64,
    total: AtomicU64,
    cancelled: AtomicBool,
}

impl Transfer {
    /// Bytes moved and bytes expected.
    #[must_use]
    pub fn progress(&self) -> (u64, u64) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn expect(&self, bytes: u64) {
        self.total.fetch_add(bytes, Ordering::Relaxed);
    }

    fn advance(&self, bytes: usize) -> Result<(), SftpError> {
        self.done.fetch_add(bytes as u64, Ordering::Relaxed);
        if self.is_cancelled() {
            return Err(SftpError::Cancelled);
        }
        Ok(())
    }
}

#[allow(clippy::needless_pass_by_value, reason = "used as a map_err callback")]
fn protocol(error: russh_sftp::client::error::Error) -> SftpError {
    SftpError::Protocol(error.to_string())
}

/// One remote directory entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: Option<u64>,
    /// Unix mode, with the file type bits.
    pub mode: Option<u32>,
}

/// A blocking SFTP client. Call it off the UI thread.
pub struct SftpClient {
    runtime: tokio::runtime::Runtime,
    session: SftpSession,
    /// Its own connection, or `None` when it runs on a shell session's connection.
    _connection: Option<SshConnection>,
}

fn join_remote(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

fn temporary_name(name: &str) -> String {
    let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    format!(".{name}.part{}-{serial}", std::process::id())
}

fn create_private(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

impl SftpClient {
    /// Connects with the same host key checks as a terminal session.
    ///
    /// # Errors
    /// Returns an error for an untrusted key, failed authentication or a refused subsystem.
    pub fn connect(config: &SshConfig, known: &KnownHosts) -> Result<Self, SftpError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (connection, session) = runtime.block_on(async {
            let (connection, stream) = open_subsystem(config, known, "sftp").await?;
            let session = SftpSession::new(stream).await.map_err(protocol)?;
            Ok::<_, SftpError>((connection, session))
        })?;
        Ok(Self {
            runtime,
            session,
            _connection: Some(connection),
        })
    }

    /// Runs over a subsystem stream of an open shell session, as Tabby's SFTP panel.
    ///
    /// # Errors
    /// Returns an error if the SFTP handshake fails.
    pub fn over(stream: SshStream) -> Result<Self, SftpError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let session =
            runtime.block_on(async { SftpSession::new(stream).await.map_err(protocol) })?;
        Ok(Self {
            runtime,
            session,
            _connection: None,
        })
    }

    /// Lists a directory. Entries with unsafe names are left out.
    ///
    /// # Errors
    /// Returns an error if the directory cannot be read.
    pub fn list(&self, path: &str) -> Result<Vec<RemoteEntry>, SftpError> {
        let entries = self
            .runtime
            .block_on(self.session.read_dir(path))
            .map_err(protocol)?;
        let mut listed: Vec<RemoteEntry> = entries
            .filter(|entry| safe_file_name(&entry.file_name()) == Some(entry.file_name().as_str()))
            .map(|entry| {
                let metadata = entry.metadata();
                RemoteEntry {
                    name: entry.file_name(),
                    is_dir: metadata.is_dir(),
                    is_symlink: metadata.is_symlink(),
                    size: metadata.size.unwrap_or(0),
                    modified: metadata.mtime.map(u64::from),
                    mode: metadata.permissions,
                }
            })
            .collect();
        listed.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(listed)
    }

    /// Downloads into `dir` under the remote base name. Existing paths are never replaced.
    ///
    /// # Errors
    /// Returns an error for an unsafe name, an existing target or a failed transfer.
    pub fn download(&self, remote: &str, dir: &Path) -> Result<PathBuf, SftpError> {
        self.download_with(remote, dir, &Transfer::default())
    }

    /// Like [`SftpClient::download`], reporting progress to `transfer`.
    ///
    /// # Errors
    /// Also returns [`SftpError::Cancelled`]. A cancelled download leaves no file.
    pub fn download_with(
        &self,
        remote: &str,
        dir: &Path,
        transfer: &Transfer,
    ) -> Result<PathBuf, SftpError> {
        let name = safe_file_name(remote).ok_or(SftpError::UnsafeName)?;
        self.download_as(remote, &dir.join(name), transfer)
    }

    /// Downloads to `target`, the path picked in a save dialog. An existing path is never replaced.
    ///
    /// # Errors
    /// Returns an error for an existing target, a failed transfer or a cancel.
    pub fn download_as(
        &self,
        remote: &str,
        target: &Path,
        transfer: &Transfer,
    ) -> Result<PathBuf, SftpError> {
        let dir = target.parent().ok_or(SftpError::UnsafeName)?;
        let name = target
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(SftpError::UnsafeName)?;
        if transfer.total.load(Ordering::Relaxed) == 0 {
            let size = self
                .runtime
                .block_on(self.session.metadata(remote))
                .map_err(protocol)?
                .size
                .unwrap_or(0);
            transfer.expect(size);
        }
        let target = target.to_path_buf();
        // `symlink_metadata` also sees a dangling link, which `exists` reports as absent.
        if fs::symlink_metadata(&target).is_ok() {
            return Err(SftpError::Exists(target));
        }
        let partial = dir.join(temporary_name(name));
        let mut output = create_private(&partial)?;
        // A hard link fails if the target appeared meanwhile, unlike a rename.
        let result = self.fetch(remote, &mut output, transfer).and_then(|()| {
            fs::hard_link(&partial, &target).map_err(|error| {
                if error.kind() == ErrorKind::AlreadyExists {
                    SftpError::Exists(target.clone())
                } else {
                    SftpError::Io(error)
                }
            })
        });
        let _ = fs::remove_file(&partial);
        result.map(|()| target)
    }

    fn fetch(
        &self,
        remote: &str,
        output: &mut fs::File,
        transfer: &Transfer,
    ) -> Result<(), SftpError> {
        if transfer.is_cancelled() {
            return Err(SftpError::Cancelled);
        }
        self.runtime.block_on(async {
            let mut source = self.session.open(remote).await.map_err(protocol)?;
            let mut buffer = vec![0; CHUNK];
            loop {
                let count = source.read(&mut buffer).await?;
                if count == 0 {
                    break;
                }
                output.write_all(&buffer[..count])?;
                transfer.advance(count)?;
            }
            output.sync_all()?;
            Ok(())
        })
    }

    /// Uploads a local file into a remote directory. An existing remote file is never replaced.
    ///
    /// # Errors
    /// Returns an error if the name is unsafe, the file exists or the transfer fails.
    pub fn upload(&self, local: &Path, remote_dir: &str) -> Result<(), SftpError> {
        let transfer = Transfer::default();
        transfer.expect(fs::metadata(local)?.len());
        self.upload_with(local, remote_dir, &transfer)
    }

    /// Like [`SftpClient::upload`], reporting progress to `transfer`.
    ///
    /// # Errors
    /// Also returns [`SftpError::Cancelled`]. A cancelled upload leaves no remote file.
    pub fn upload_with(
        &self,
        local: &Path,
        remote_dir: &str,
        transfer: &Transfer,
    ) -> Result<(), SftpError> {
        let name = local
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(SftpError::UnsafeName)?;
        let name = safe_file_name(name).ok_or(SftpError::UnsafeName)?;
        let remote = join_remote(remote_dir, name);
        let temporary = join_remote(remote_dir, &temporary_name(name));
        let mut input = fs::File::open(local)?;
        self.runtime.block_on(async {
            if self
                .session
                .try_exists(remote.clone())
                .await
                .map_err(protocol)?
            {
                return Err(SftpError::RemoteExists(remote));
            }
            let sent = self.send(&mut input, &temporary, transfer).await;
            let published = match sent {
                // SFTP version 3 rename fails when the target exists.
                Ok(()) => self
                    .session
                    .rename(temporary.clone(), remote)
                    .await
                    .map_err(protocol),
                Err(error) => Err(error),
            };
            if published.is_err() {
                let _ = self.session.remove_file(temporary).await;
            }
            published
        })
    }

    /// Creates a remote directory.
    ///
    /// # Errors
    /// Returns an error if it exists or cannot be created.
    pub fn create_dir(&self, path: &str) -> Result<(), SftpError> {
        self.runtime
            .block_on(self.session.create_dir(path))
            .map_err(protocol)
    }

    /// Whether a remote path is a directory, following symbolic links.
    ///
    /// # Errors
    /// Returns an error if the path does not exist.
    pub fn is_dir(&self, path: &str) -> Result<bool, SftpError> {
        Ok(self
            .runtime
            .block_on(self.session.metadata(path))
            .map_err(protocol)?
            .is_dir())
    }

    /// Deletes a file, or a directory with everything in it. Links are removed, not followed.
    ///
    /// # Errors
    /// Returns an error if something cannot be deleted. What was deleted before stays deleted.
    pub fn remove(&self, path: &str) -> Result<(), SftpError> {
        let metadata = self
            .runtime
            .block_on(self.session.symlink_metadata(path))
            .map_err(protocol)?;
        if !metadata.is_dir() {
            return self
                .runtime
                .block_on(self.session.remove_file(path))
                .map_err(protocol);
        }
        for entry in self.children(path)? {
            self.remove(&join_remote(path, &entry))?;
        }
        self.runtime
            .block_on(self.session.remove_dir(path))
            .map_err(protocol)
    }

    /// Names in a directory, without `.` and `..`. Unsafe names are refused.
    fn children(&self, path: &str) -> Result<Vec<String>, SftpError> {
        let entries = self
            .runtime
            .block_on(self.session.read_dir(path))
            .map_err(protocol)?;
        entries
            .map(|entry| entry.file_name())
            .filter(|name| name != "." && name != "..")
            .map(|name| {
                (safe_file_name(&name) == Some(name.as_str()))
                    .then_some(name)
                    .ok_or(SftpError::UnsafeName)
            })
            .collect()
    }

    /// Bytes in a remote tree, so progress has a total before the transfer starts.
    fn tree_size(&self, path: &str) -> Result<u64, SftpError> {
        let metadata = self
            .runtime
            .block_on(self.session.symlink_metadata(path))
            .map_err(protocol)?;
        if !metadata.is_dir() {
            return Ok(if metadata.is_symlink() {
                0
            } else {
                metadata.size.unwrap_or(0)
            });
        }
        let mut total = 0;
        for name in self.children(path)? {
            total += self.tree_size(&join_remote(path, &name))?;
        }
        Ok(total)
    }

    /// Downloads a remote directory into a new directory under `parent`. An existing local
    /// path is never merged into. Symbolic links are skipped.
    ///
    /// # Errors
    /// Returns an error for an unsafe name, an existing target, a failed transfer or a cancel.
    pub fn download_dir(
        &self,
        remote: &str,
        parent: &Path,
        transfer: &Transfer,
    ) -> Result<PathBuf, SftpError> {
        let name = safe_file_name(remote).ok_or(SftpError::UnsafeName)?;
        let target = parent.join(name);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(SftpError::Exists(target));
        }
        transfer.expect(self.tree_size(remote)?);
        self.fetch_tree(remote, &target, transfer)?;
        Ok(target)
    }

    fn fetch_tree(&self, remote: &str, local: &Path, transfer: &Transfer) -> Result<(), SftpError> {
        fs::create_dir(local)?;
        for name in self.children(remote)? {
            let path = join_remote(remote, &name);
            let metadata = self
                .runtime
                .block_on(self.session.symlink_metadata(path.as_str()))
                .map_err(protocol)?;
            if metadata.is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                self.fetch_tree(&path, &local.join(&name), transfer)?;
            } else {
                self.download_with(&path, local, transfer)?;
            }
        }
        Ok(())
    }

    /// Uploads a local directory into a new remote directory under `remote_parent`.
    /// An existing remote directory is never merged into. Symbolic links are skipped.
    ///
    /// # Errors
    /// Returns an error for an unsafe name, an existing target, a failed transfer or a cancel.
    pub fn upload_dir(
        &self,
        local: &Path,
        remote_parent: &str,
        transfer: &Transfer,
    ) -> Result<(), SftpError> {
        transfer.expect(local_tree_size(local)?);
        self.send_tree(local, remote_parent, transfer)
    }

    fn send_tree(
        &self,
        local: &Path,
        remote_parent: &str,
        transfer: &Transfer,
    ) -> Result<(), SftpError> {
        let name = local
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(safe_file_name)
            .ok_or(SftpError::UnsafeName)?;
        let remote = join_remote(remote_parent, name);
        self.create_dir(&remote)
            .map_err(|_| SftpError::RemoteExists(remote.clone()))?;
        for entry in fs::read_dir(local)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                self.send_tree(&entry.path(), &remote, transfer)?;
            } else {
                self.upload_with(&entry.path(), &remote, transfer)?;
            }
        }
        Ok(())
    }

    async fn send(
        &self,
        input: &mut fs::File,
        remote: &str,
        transfer: &Transfer,
    ) -> Result<(), SftpError> {
        if transfer.is_cancelled() {
            return Err(SftpError::Cancelled);
        }
        let mut target = self.session.create(remote).await.map_err(protocol)?;
        let mut buffer = vec![0; CHUNK];
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            target.write_all(&buffer[..count]).await?;
            transfer.advance(count)?;
        }
        target.shutdown().await?;
        Ok(())
    }
}

/// Bytes in a local tree, without following symbolic links.
fn local_tree_size(path: &Path) -> Result<u64, SftpError> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_symlink() {
        return Ok(0);
    }
    if !metadata.is_dir() {
        return Ok(metadata.len());
    }
    let mut total = 0;
    for entry in fs::read_dir(path)? {
        total += local_tree_size(&entry?.path())?;
    }
    Ok(total)
}
