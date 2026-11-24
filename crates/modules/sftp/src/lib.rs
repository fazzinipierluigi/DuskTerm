//! `DuskTerm` sftp module: file transfer over an authenticated SSH connection.

use dt_core::files::safe_file_name;
use dt_mod_ssh::{KnownHosts, SshConfig, SshConnection, SshError, open_subsystem};
use russh_sftp::client::SftpSession;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CHUNK: usize = 64 * 1024;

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
    _connection: SshConnection,
}

fn join_remote(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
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
            _connection: connection,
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

    /// Downloads into `dir` under the remote base name. Existing files are never overwritten.
    ///
    /// # Errors
    /// Returns an error for an unsafe name, an existing target or a failed transfer.
    pub fn download(&self, remote: &str, dir: &Path) -> Result<PathBuf, SftpError> {
        let name = safe_file_name(remote).ok_or(SftpError::UnsafeName)?;
        let target = dir.join(name);
        if target.exists() {
            return Err(SftpError::Exists(target));
        }
        let partial = dir.join(format!(".{name}.part{}", std::process::id()));
        let result = self.fetch(remote, &partial).and_then(|()| {
            if target.exists() {
                return Err(SftpError::Exists(target.clone()));
            }
            fs::rename(&partial, &target).map_err(SftpError::from)
        });
        if result.is_err() {
            let _ = fs::remove_file(&partial);
        }
        result.map(|()| target)
    }

    fn fetch(&self, remote: &str, partial: &Path) -> Result<(), SftpError> {
        self.runtime.block_on(async {
            let mut source = self.session.open(remote).await.map_err(protocol)?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(partial)?;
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

    /// Uploads a local file into a remote directory.
    ///
    /// # Errors
    /// Returns an error if the file has no safe name or the transfer fails.
    pub fn upload(&self, local: &Path, remote_dir: &str) -> Result<(), SftpError> {
        let name = local
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(SftpError::UnsafeName)?;
        let name = safe_file_name(name).ok_or(SftpError::UnsafeName)?;
        let remote = join_remote(remote_dir, name);
        let mut input = fs::File::open(local)?;
        self.runtime.block_on(async {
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
        })
    }
}
