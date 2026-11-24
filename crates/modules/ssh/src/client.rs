//! SSH connection on its own thread with a single-threaded runtime.

use crate::known_hosts::KnownHosts;
use dt_pty::{PtySink, TerminalBackend};
use russh::client::{self, Handle};
use russh::keys::ssh_key::HashAlg;
use russh::keys::{PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate, decode_secret_key};
use russh::{ChannelMsg, Disconnect};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use zeroize::Zeroizing;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const TERM: &str = "xterm-256color";

/// SSH failure. Messages never contain credentials.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum SshError {
    #[error("the server key is not trusted yet: {fingerprint}")]
    UnknownHostKey { fingerprint: String },
    #[error("the server key changed, expected {expected}, found {found}")]
    ChangedHostKey { expected: String, found: String },
    #[error("authentication failed")]
    AuthFailed,
    #[error("the private key could not be read")]
    BadKey,
    #[error("connection timed out")]
    Timeout,
    #[error("connection failed: {0}")]
    Connect(String),
}

/// Where to connect.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshTarget {
    pub host: String,
    pub port: u16,
    pub user: String,
}

/// Credentials, wiped from memory when dropped.
pub enum SshAuth {
    Password(Zeroizing<String>),
    Key {
        pem: Zeroizing<String>,
        passphrase: Option<Zeroizing<String>>,
    },
}

/// How to open a session.
pub struct SshConfig {
    pub target: SshTarget,
    pub auth: SshAuth,
    pub cols: u16,
    pub rows: u16,
}

enum Command {
    Write(Vec<u8>),
    Resize(u16, u16),
}

struct Client {
    expected: Option<String>,
    rejection: Arc<Mutex<Option<SshError>>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "required by the russh trait"
    )]
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // A certificate is pinned by its underlying key. Its CA is not trusted on its own.
        let found = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(certificate) => {
                PublicKey::from(certificate.public_key().clone())
            }
        }
        .fingerprint(HashAlg::Sha256)
        .to_string();
        let rejection = match &self.expected {
            Some(expected) if *expected == found => return Ok(true),
            Some(expected) => SshError::ChangedHostKey {
                expected: expected.clone(),
                found,
            },
            None => SshError::UnknownHostKey { fingerprint: found },
        };
        if let Ok(mut slot) = self.rejection.lock() {
            *slot = Some(rejection);
        }
        Ok(false)
    }
}

/// A running remote shell. Dropping it closes the connection.
pub struct SshSession {
    commands: UnboundedSender<Command>,
}

async fn authenticate(
    handle: &mut Handle<Client>,
    user: &str,
    auth: &SshAuth,
) -> Result<(), SshError> {
    let connect = |error: russh::Error| SshError::Connect(error.to_string());
    let result = match auth {
        SshAuth::Password(password) => handle
            .authenticate_password(user, password.as_str())
            .await
            .map_err(connect)?,
        SshAuth::Key { pem, passphrase } => {
            let key = decode_secret_key(pem, passphrase.as_ref().map(|text| text.as_str()))
                .map_err(|_| SshError::BadKey)?;
            let hash = handle
                .best_supported_rsa_hash()
                .await
                .map_err(connect)?
                .flatten();
            let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
            handle
                .authenticate_publickey(user, key)
                .await
                .map_err(connect)?
        }
    };
    if result.success() {
        Ok(())
    } else {
        Err(SshError::AuthFailed)
    }
}

async fn authenticated(
    config: &SshConfig,
    expected: Option<String>,
) -> Result<Handle<Client>, SshError> {
    let rejection = Arc::new(Mutex::new(None));
    let handler = Client {
        expected,
        rejection: rejection.clone(),
    };
    let settings = Arc::new(client::Config::default());
    let address = (config.target.host.as_str(), config.target.port);
    let mut handle = match client::connect(settings, address, handler).await {
        Ok(handle) => handle,
        Err(error) => {
            let rejected = rejection.lock().ok().and_then(|mut slot| slot.take());
            return Err(rejected.unwrap_or_else(|| SshError::Connect(error.to_string())));
        }
    };
    authenticate(&mut handle, &config.target.user, &config.auth).await?;
    Ok(handle)
}

async fn establish(
    config: &SshConfig,
    expected: Option<String>,
) -> Result<(Handle<Client>, russh::Channel<client::Msg>), SshError> {
    let handle = authenticated(config, expected).await?;
    let connect = |error: russh::Error| SshError::Connect(error.to_string());
    let channel = handle.channel_open_session().await.map_err(connect)?;
    channel
        .request_pty(
            true,
            TERM,
            u32::from(config.cols),
            u32::from(config.rows),
            0,
            0,
            &[],
        )
        .await
        .map_err(connect)?;
    channel.request_shell(true).await.map_err(connect)?;
    Ok((handle, channel))
}

async fn pump(
    handle: Handle<Client>,
    mut channel: russh::Channel<client::Msg>,
    sink: &dyn PtySink,
    mut commands: UnboundedReceiver<Command>,
) {
    let mut code = None;
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Write(bytes)) => {
                    if channel.data(bytes.as_slice()).await.is_err() {
                        break;
                    }
                }
                Some(Command::Resize(cols, rows)) => {
                    if let Err(error) = channel.window_change(u32::from(cols), u32::from(rows), 0, 0).await {
                        tracing::warn!(%error, "failed to resize the remote terminal");
                    }
                }
                None => break,
            },
            message = channel.wait() => match message {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => sink.output(&data),
                Some(ChannelMsg::ExitStatus { exit_status }) => code = i32::try_from(exit_status).ok(),
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            },
        }
    }
    let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
    sink.exited(code);
}

/// Keeps an authenticated connection open.
pub struct SshConnection {
    _handle: Handle<Client>,
}

/// A byte stream over an SSH channel.
pub type SshStream = russh::ChannelStream<client::Msg>;

/// Opens a subsystem such as `sftp`, after the same host key and credential checks as a shell.
///
/// # Errors
/// Returns [`SshError`] for an untrusted key, failed authentication or a refused subsystem.
pub async fn open_subsystem(
    config: &SshConfig,
    known: &KnownHosts,
    name: &str,
) -> Result<(SshConnection, SshStream), SshError> {
    let expected = known
        .fingerprint(&config.target.host, config.target.port)
        .map(str::to_owned);
    let opened = async {
        let handle = authenticated(config, expected).await?;
        let connect = |error: russh::Error| SshError::Connect(error.to_string());
        let channel = handle.channel_open_session().await.map_err(connect)?;
        channel
            .request_subsystem(true, name)
            .await
            .map_err(connect)?;
        Ok::<_, SshError>((SshConnection { _handle: handle }, channel.into_stream()))
    };
    tokio::time::timeout(CONNECT_TIMEOUT, opened)
        .await
        .map_err(|_| SshError::Timeout)?
}

/// Reads a server's key fingerprint. No credentials are sent. Blocks, so call it off the UI thread.
///
/// # Errors
/// Returns [`SshError`] if the server cannot be reached.
pub fn probe_host_key(host: &str, port: u16) -> Result<String, SshError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| SshError::Connect(error.to_string()))?;
    runtime.block_on(async {
        let rejection = Arc::new(Mutex::new(None));
        let handler = Client {
            expected: None,
            rejection: rejection.clone(),
        };
        let attempt = client::connect(Arc::new(client::Config::default()), (host, port), handler);
        let outcome = tokio::time::timeout(CONNECT_TIMEOUT, attempt)
            .await
            .map_err(|_| SshError::Timeout)?;
        let rejected = rejection.lock().ok().and_then(|mut slot| slot.take());
        match (rejected, outcome) {
            (Some(SshError::UnknownHostKey { fingerprint }), _) => Ok(fingerprint),
            (_, Err(error)) => Err(SshError::Connect(error.to_string())),
            (_, Ok(_)) => Err(SshError::Connect("the server sent no host key".to_owned())),
        }
    })
}

impl TerminalBackend for SshSession {
    fn write(&self, bytes: Vec<u8>) {
        Self::write(self, bytes);
    }

    fn resize(&self, cols: u16, rows: u16) {
        Self::resize(self, cols, rows);
    }
}

impl SshSession {
    /// Connects and opens a shell. Blocks until the session is ready, so call it off the UI thread.
    /// Credentials are sent only after the server key matches `known`.
    ///
    /// # Errors
    /// Returns [`SshError`] for an untrusted key, failed authentication or a network failure.
    pub fn connect(
        config: SshConfig,
        known: &KnownHosts,
        sink: impl PtySink,
    ) -> Result<Self, SshError> {
        let expected = known
            .fingerprint(&config.target.host, config.target.port)
            .map(str::to_owned);
        let (commands, receiver) = unbounded_channel();
        let (ready, started) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("dt-ssh".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = ready.send(Err(SshError::Connect(error.to_string())));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let opened =
                        tokio::time::timeout(CONNECT_TIMEOUT, establish(&config, expected)).await;
                    drop(config);
                    match opened {
                        Ok(Ok((handle, channel))) => {
                            if ready.send(Ok(())).is_ok() {
                                pump(handle, channel, &sink, receiver).await;
                            }
                        }
                        Ok(Err(error)) => {
                            let _ = ready.send(Err(error));
                        }
                        Err(_) => {
                            let _ = ready.send(Err(SshError::Timeout));
                        }
                    }
                });
            })
            .map_err(|error| SshError::Connect(error.to_string()))?;
        started
            .recv()
            .map_err(|_| SshError::Connect("the connection thread stopped".to_owned()))??;
        Ok(Self { commands })
    }

    /// Queues input for the remote shell without blocking.
    pub fn write(&self, bytes: Vec<u8>) {
        let _ = self.commands.send(Command::Write(bytes));
    }

    /// Resizes the remote terminal.
    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.commands.send(Command::Resize(cols, rows));
    }
}
