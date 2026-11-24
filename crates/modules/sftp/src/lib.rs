//! `DuskTerm` sftp module: file transfer over an authenticated SSH connection.

use dt_core::files::safe_file_name;
use dt_mod_ssh::{KnownHosts, SshConfig, SshConnection, SshError, SshStream, open_subsystem};
use russh_sftp::client::SftpSession;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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
    pub size: u64,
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
                    size: metadata.size.unwrap_or(0),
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
        let name = safe_file_name(remote).ok_or(SftpError::UnsafeName)?;
        let target = dir.join(name);
        // `symlink_metadata` also sees a dangling link, which `exists` reports as absent.
        if fs::symlink_metadata(&target).is_ok() {
            return Err(SftpError::Exists(target));
        }
        let partial = dir.join(temporary_name(name));
        let mut output = create_private(&partial)?;
        // A hard link fails if the target appeared meanwhile, unlike a rename.
        let result = self.fetch(remote, &mut output).and_then(|()| {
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

    fn fetch(&self, remote: &str, output: &mut fs::File) -> Result<(), SftpError> {
        self.runtime.block_on(async {
            let mut source = self.session.open(remote).await.map_err(protocol)?;
            let mut buffer = vec![0; CHUNK];
            loop {
                let count = source.read(&mut buffer).await?;
                if count == 0 {
                    break;
                }
                output.write_all(&buffer[..count])?;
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
            let sent = self.send(&mut input, &temporary).await;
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

    async fn send(&self, input: &mut fs::File, remote: &str) -> Result<(), SftpError> {
        let mut target = self.session.create(remote).await.map_err(protocol)?;
        let mut buffer = vec![0; CHUNK];
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            target.write_all(&buffer[..count]).await?;
        }
        target.shutdown().await?;
        Ok(())
    }
}
