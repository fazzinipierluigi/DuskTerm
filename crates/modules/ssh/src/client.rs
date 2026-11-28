//! SSH connection on its own thread with a single-threaded runtime.

use crate::known_hosts::{HostKey, HostKeyStatus, KnownHosts, key_family};
use dt_config::{AgentType, SshSettings};
use dt_pty::{PtySink, TerminalBackend};
use russh::client::{self, Handle};
use russh::keys::ssh_key::HashAlg;
use russh::keys::{
    PrivateKeyWithHashAlg, PublicKey, PublicKeyBase64, PublicKeyOrCertificate, decode_secret_key,
};
use russh::{ChannelMsg, Disconnect};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const CANCEL_POLL: Duration = Duration::from_millis(25);
const TERM: &str = "xterm-256color";

/// SSH failure. Messages never contain credentials.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum SshError {
    #[error("the server key is not trusted yet: {fingerprint}")]
    UnknownHostKey {
        fingerprint: String,
        /// The key's algorithm, so it is trusted beside the server's keys of other algorithms.
        algorithm: String,
        /// The key blob in base64, so it is trusted as a full OpenSSH `known_hosts` line.
        public_key: String,
    },
    #[error("the server key changed, expected {expected}, found {found}")]
    ChangedHostKey { expected: String, found: String },
    #[error("the server key is revoked: {fingerprint}")]
    RevokedHostKey { fingerprint: String },
    #[error("authentication failed")]
    AuthFailed,
    #[error("the private key could not be read")]
    BadKey,
    #[error("the connection was cancelled")]
    Cancelled,
    #[error("connection timed out")]
    Timeout,
    #[error("connection failed: {0}")]
    Connect(String),
    #[error("the SSH agent is not available: {0}")]
    Agent(String),
}

/// Returns true once the connection attempt is no longer wanted.
pub type CancelCheck = Arc<dyn Fn() -> bool + Send + Sync>;

/// Where to connect.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshTarget {
    pub host: String,
    pub port: u16,
    pub user: String,
}

/// Credentials, wiped from memory when dropped (copies too).
#[derive(Clone)]
pub enum SshAuth {
    Password(Zeroizing<String>),
    Key {
        pem: Zeroizing<String>,
        passphrase: Option<Zeroizing<String>>,
    },
    /// The keys of an SSH agent, as Tabby's "Agent" method.
    Agent {
        source: AgentSource,
    },
    /// Tabby's "Interactive" method: every server prompt goes to the [`Prompter`].
    Interactive,
}

/// A keyboard-interactive round the client cannot answer alone, such as a one-time code.
#[derive(Clone, Debug)]
pub struct PromptRequest {
    pub name: String,
    pub instructions: String,
    /// Each prompt with whether its answer may be shown while typed.
    pub prompts: Vec<(String, bool)>,
}

/// Where the user's answers to a [`PromptRequest`] go.
pub type PromptReply = oneshot::Sender<Option<Vec<Zeroizing<String>>>>;

/// A reply channel for a [`Prompter`]: the sender goes to the UI, the receiver back to the client.
#[must_use]
pub fn prompt_reply() -> (
    PromptReply,
    oneshot::Receiver<Option<Vec<Zeroizing<String>>>>,
) {
    oneshot::channel()
}

/// Asks the user. The answers come back on the receiver, one per prompt; `None` cancels.
pub type Prompter =
    Arc<dyn Fn(PromptRequest) -> oneshot::Receiver<Option<Vec<Zeroizing<String>>>> + Send + Sync>;

/// OpenSSH for Windows' agent pipe, Tabby's default for the "Named pipe" agent type.
pub const WINDOWS_OPENSSH_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";

/// Where the SSH agent listens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AgentSource {
    /// `SSH_AUTH_SOCK`: a Unix socket, or on Windows a named pipe path.
    Socket(std::path::PathBuf),
    /// A Windows named pipe, such as [`WINDOWS_OPENSSH_PIPE`].
    NamedPipe(std::path::PathBuf),
    /// `PuTTY`'s Pageant, on Windows.
    Pageant,
}

/// Picks the agent as Tabby's `getAgentConnectionSpec`: a set `SSH_AUTH_SOCK` wins; then
/// "Automatic" takes OpenSSH's pipe when it exists, else Pageant when it runs, else nothing.
#[must_use]
pub fn choose_agent(
    kind: AgentType,
    path: Option<&str>,
    env_socket: Option<std::path::PathBuf>,
    pipe_exists: bool,
    pageant_running: bool,
) -> Option<AgentSource> {
    let default_pipe = || AgentSource::NamedPipe(WINDOWS_OPENSSH_PIPE.into());
    if let Some(socket) = env_socket {
        return Some(AgentSource::Socket(socket));
    }
    match kind {
        AgentType::Auto if pipe_exists => Some(default_pipe()),
        AgentType::Auto if pageant_running => Some(AgentSource::Pageant),
        AgentType::Auto => None,
        AgentType::Pageant => Some(AgentSource::Pageant),
        AgentType::Pipe => Some(
            path.map(str::trim)
                .filter(|path| !path.is_empty())
                .map_or_else(default_pipe, |path| AgentSource::NamedPipe(path.into())),
        ),
    }
}

/// The running SSH agent's socket, from `SSH_AUTH_SOCK`.
fn env_socket() -> Option<std::path::PathBuf> {
    std::env::var_os("SSH_AUTH_SOCK")
        .filter(|path| !path.is_empty())
        .map(std::path::PathBuf::from)
}

/// The agent to use now, by the settings' agent type. Windows probes OpenSSH's pipe and
/// Pageant only when needed; elsewhere only `SSH_AUTH_SOCK` counts.
#[must_use]
pub fn agent_source(settings: &SshSettings) -> Option<AgentSource> {
    let env = env_socket();
    #[cfg(windows)]
    {
        let auto = env.is_none() && settings.agent_type == AgentType::Auto;
        let pipe_exists = auto && windows_pipe_exists(WINDOWS_OPENSSH_PIPE);
        let pageant_running = auto && !pipe_exists && pageant_running();
        choose_agent(
            settings.agent_type,
            settings.agent_path.as_deref(),
            env,
            pipe_exists,
            pageant_running,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = settings;
        env.map(AgentSource::Socket)
    }
}

/// Whether the named pipe exists. A busy pipe exists too, as Tabby's `EBUSY`.
#[cfg(windows)]
fn windows_pipe_exists(pipe: &str) -> bool {
    const ERROR_PIPE_BUSY: i32 = 231;
    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe)
    {
        Ok(_) => true,
        Err(error) => error.raw_os_error() == Some(ERROR_PIPE_BUSY),
    }
}

/// Whether Pageant answers. Its window-message transport opens without Pageant running, so an
/// identities request is what tells.
#[cfg(windows)]
fn pageant_running() -> bool {
    use russh::keys::agent::client::AgentClient;
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    runtime.block_on(async {
        let probe = async {
            let mut agent = AgentClient::connect_pageant().await.ok()?;
            agent.request_identities().await.ok()
        };
        matches!(
            tokio::time::timeout(std::time::Duration::from_secs(1), probe).await,
            Ok(Some(_))
        )
    })
}

type AgentConnection = russh::keys::agent::client::AgentClient<
    Box<dyn russh::keys::agent::client::AgentStream + Send + Unpin>,
>;

/// Connects to the agent at `source`.
async fn connect_agent(source: &AgentSource) -> Result<AgentConnection, SshError> {
    use russh::keys::agent::client::AgentClient;
    let agent_error = |error: &dyn std::fmt::Display| SshError::Agent(error.to_string());
    match source {
        #[cfg(unix)]
        AgentSource::Socket(socket) => AgentClient::connect_uds(socket)
            .await
            .map(AgentClient::dynamic)
            .map_err(|error| agent_error(&error)),
        #[cfg(windows)]
        AgentSource::Socket(pipe) | AgentSource::NamedPipe(pipe) => {
            AgentClient::connect_named_pipe(pipe)
                .await
                .map(AgentClient::dynamic)
                .map_err(|error| agent_error(&error))
        }
        #[cfg(windows)]
        AgentSource::Pageant => AgentClient::connect_pageant()
            .await
            .map(AgentClient::dynamic)
            .map_err(|error| agent_error(&error)),
        #[cfg(not(windows))]
        AgentSource::NamedPipe(_) | AgentSource::Pageant => Err(SshError::Agent(
            "named pipes and Pageant exist only on Windows".to_owned(),
        )),
    }
}

/// Tries every identity of the agent at `source`. Returns whether one was accepted.
async fn agent_login(
    handle: &mut Handle<Client>,
    user: &str,
    source: &AgentSource,
) -> Result<bool, SshError> {
    use russh::keys::agent::AgentIdentity;
    let agent_error = |error: &dyn std::fmt::Display| SshError::Agent(error.to_string());
    let mut agent = connect_agent(source).await?;
    let identities = agent
        .request_identities()
        .await
        .map_err(|error| agent_error(&error))?;
    let hash = handle
        .best_supported_rsa_hash()
        .await
        .map_err(|error| SshError::Connect(error.to_string()))?
        .flatten();
    for identity in identities {
        let AgentIdentity::PublicKey { key, .. } = identity else {
            continue;
        };
        let result = handle
            .authenticate_publickey_with(user, key, hash, &mut agent)
            .await
            .map_err(|error| agent_error(&error))?;
        if result.success() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A local port forwarded through the server, as Tabby's "Local" forwarded ports: connections to
/// `bind_host:bind_port` on this machine reach `target_host:target_port` from the server.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalForward {
    pub bind_host: String,
    pub bind_port: u16,
    pub target_host: String,
    pub target_port: u16,
    /// Tabby's "Dynamic": a SOCKS5 proxy whose clients choose the target; `target_*` unused.
    pub dynamic: bool,
    /// Tabby's "Remote": the server listens on `bind_*` and connections reach `target_*` from
    /// this machine.
    pub remote: bool,
}

/// Where connections to a remote forwarded port go: `(server port) -> (local host, port)`.
type RemoteTargets = Arc<Mutex<std::collections::HashMap<u32, (String, u16)>>>;

/// Reads a SOCKS5 CONNECT request (no authentication) and returns its target. Replies to the
/// greeting; the caller sends the final reply once the channel is open.
async fn socks5_target(socket: &mut tokio::net::TcpStream) -> Option<(String, u16)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut head = [0u8; 2];
    socket.read_exact(&mut head).await.ok()?;
    if head[0] != 5 {
        return None;
    }
    let mut methods = vec![0u8; usize::from(head[1])];
    socket.read_exact(&mut methods).await.ok()?;
    if !methods.contains(&0) {
        let _ = socket.write_all(&[5, 0xff]).await;
        return None;
    }
    socket.write_all(&[5, 0]).await.ok()?;
    let mut request = [0u8; 4];
    socket.read_exact(&mut request).await.ok()?;
    if request[0] != 5 || request[1] != 1 {
        // Only CONNECT: BIND and UDP are refused with "command not supported".
        let _ = socket.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await;
        return None;
    }
    let host = match request[3] {
        1 => {
            let mut ip = [0u8; 4];
            socket.read_exact(&mut ip).await.ok()?;
            std::net::Ipv4Addr::from(ip).to_string()
        }
        3 => {
            let mut length = [0u8; 1];
            socket.read_exact(&mut length).await.ok()?;
            let mut name = vec![0u8; usize::from(length[0])];
            socket.read_exact(&mut name).await.ok()?;
            String::from_utf8(name).ok()?
        }
        4 => {
            let mut ip = [0u8; 16];
            socket.read_exact(&mut ip).await.ok()?;
            std::net::Ipv6Addr::from(ip).to_string()
        }
        _ => return None,
    };
    let mut port = [0u8; 2];
    socket.read_exact(&mut port).await.ok()?;
    Some((host, u16::from_be_bytes(port)))
}

/// How to open a session.
#[derive(Clone)]
pub struct SshConfig {
    pub target: SshTarget,
    pub auth: SshAuth,
    pub cols: u16,
    pub rows: u16,
    /// Local ports opened for the life of the session.
    pub forwards: Vec<LocalForward>,
    /// The local agent the server may use, as Tabby's `agentForward`. `None` refuses the
    /// server's agent channels.
    pub agent_forward: Option<AgentSource>,
    /// Tabby's jump host: the target is reached through this host's `direct-tcpip` channel.
    pub jump: Option<Box<JumpHost>>,
    /// Tabby's X11 forwarding: the local display the server's X clients reach. `None` refuses
    /// the server's X11 channels.
    pub x11: Option<crate::x11::X11Display>,
    /// Answers keyboard-interactive prompts the saved password cannot, as Tabby's prompt panel.
    pub prompter: Option<Prompter>,
    /// A command run instead of the login shell, on a terminal of `cols` x `rows`, as
    /// `ssh -t host <command>`: the server hands it to the user's shell as `$SHELL -c`, so it
    /// must be quoted for a POSIX shell (`dt_module_api::shell`). The session ends with it.
    /// `None` starts the login shell.
    pub command: Option<String>,
}

/// A host the connection goes through, with the keys trusted for it.
#[derive(Clone)]
pub struct JumpHost {
    pub config: SshConfig,
    pub known: KnownHosts,
}

enum Command {
    Write(Vec<u8>),
    Resize(u16, u16),
}

/// A new channel on the open connection.
enum ChannelKind {
    /// A subsystem such as `sftp`.
    Subsystem(String),
    /// A command run by the server's shell.
    Exec(String),
    /// A TCP connection made by the server, for port forwarding: target and originator.
    DirectTcpip(String, u16, String, u16),
}

/// A request for a new channel, answered with its stream.
type SubsystemRequest = (ChannelKind, oneshot::Sender<Result<SshStream, SshError>>);

/// What the server key must be.
#[derive(Clone, Debug)]
enum Expected {
    /// A key the store trusts for this server.
    Pinned {
        known: KnownHosts,
        host: String,
        port: u16,
    },
    /// Every key is refused and reported, to read it.
    Unknown,
    /// Host key verification is off.
    Any,
}

impl Expected {
    fn from_store(known: &KnownHosts, target: &SshTarget) -> Self {
        if known.accepts_any() {
            return Self::Any;
        }
        Self::Pinned {
            known: known.clone(),
            host: target.host.clone(),
            port: target.port,
        }
    }

    /// The algorithms of the stored keys, asked for first so the server shows a trusted key.
    fn algorithms(&self) -> Vec<String> {
        match self {
            Self::Pinned { known, host, port } => known
                .algorithms(host, *port)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            Self::Unknown | Self::Any => Vec::new(),
        }
    }
}

/// russh's settings with the server key algorithms in `first` asked for before the others, as
/// OpenSSH does for the keys in `known_hosts`. Without it a server with an Ed25519 key would
/// show that one even when only its ECDSA key is trusted.
fn client_settings(first: &[String]) -> client::Config {
    use russh::keys::ssh_key::Algorithm;
    let mut settings = client::Config::default();
    let wanted = |algorithm: &Algorithm| {
        first
            .iter()
            .any(|name| key_family(name) == key_family(algorithm.as_str()))
    };
    let (mut order, rest): (Vec<Algorithm>, Vec<Algorithm>) =
        settings.preferred.key.iter().cloned().partition(wanted);
    if !order.is_empty() {
        order.extend(rest);
        settings.preferred.key = std::borrow::Cow::Owned(order);
    }
    settings
}

struct Client {
    expected: Expected,
    rejection: Arc<Mutex<Option<SshError>>>,
    remote_targets: RemoteTargets,
    /// The agent the server's agent channels reach, when forwarding is on.
    agent: Option<AgentSource>,
    /// The jump host's connection, kept open while this one lives.
    hop: Option<Handle<Client>>,
    /// The display X11 channels reach, when forwarding is on.
    x11: Option<crate::x11::X11Display>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    /// A connection to a remote forwarded port: relay it to its local target.
    /// Tabby's agent forwarding: the server's agent channel is piped to the local agent.
    /// Without forwarding, russh would accept the channel; it is refused instead.
    async fn server_channel_open_agent_forward(
        &mut self,
        channel: russh::Channel<client::Msg>,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let Some(source) = self.agent.clone() else {
            drop(reply);
            return Ok(());
        };
        let Ok(agent) = connect_agent(&source).await else {
            drop(reply);
            return Ok(());
        };
        let mut agent = agent.into_inner();
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut agent).await;
        });
        Ok(())
    }

    /// Tabby's X11 forwarding: an X client on the server reaches the local display. Without
    /// forwarding, russh would accept the channel; it is refused instead.
    async fn server_channel_open_x11(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _: &str,
        _: u32,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let Some(display) = self.x11.clone() else {
            drop(reply);
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let stream = channel.into_stream();
            let relayed = match &display.target {
                #[cfg(unix)]
                crate::x11::X11Target::Unix(path) => {
                    match tokio::net::UnixStream::connect(path).await {
                        Ok(local) => crate::x11::relay(stream, local, &display).await,
                        Err(error) => Err(error),
                    }
                }
                // X servers on Windows (VcXsrv, Xming) listen on TCP only.
                #[cfg(not(unix))]
                crate::x11::X11Target::Unix(_) => {
                    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
                }
                crate::x11::X11Target::Tcp(host, port) => {
                    match tokio::net::TcpStream::connect((host.as_str(), *port)).await {
                        Ok(local) => crate::x11::relay(stream, local, &display).await,
                        Err(error) => Err(error),
                    }
                }
            };
            if let Err(error) = relayed {
                tracing::debug!(%error, "X11 channel closed");
            }
        });
        Ok(())
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _: &str,
        connected_port: u32,
        _: &str,
        _: u32,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let target = self
            .remote_targets
            .lock()
            .ok()
            .and_then(|targets| targets.get(&connected_port).cloned());
        let Some((host, port)) = target else {
            // Unknown ports are refused by dropping the reply.
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            if let Ok(mut local) = tokio::net::TcpStream::connect((host.as_str(), port)).await {
                let mut stream = channel.into_stream();
                let _ = tokio::io::copy_bidirectional(&mut local, &mut stream).await;
            }
        });
        Ok(())
    }

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "required by the russh trait"
    )]
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // A certificate is pinned by its underlying key. Its CA is not trusted on its own.
        let public = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(certificate) => {
                PublicKey::from(certificate.public_key().clone())
            }
        };
        let found = HostKey {
            algorithm: key_algorithm(key),
            fingerprint: public.fingerprint(HashAlg::Sha256).to_string(),
            public_key: Some(public.public_key_base64()),
        };
        let rejection = match &self.expected {
            Expected::Any => return Ok(true),
            Expected::Pinned { known, host, port } => match known.status_of(host, *port, &found) {
                HostKeyStatus::Known => return Ok(true),
                HostKeyStatus::Changed => SshError::ChangedHostKey {
                    expected: known
                        .conflicting(host, *port, &found)
                        .unwrap_or_default()
                        .to_owned(),
                    found: found.fingerprint,
                },
                HostKeyStatus::Revoked => SshError::RevokedHostKey {
                    fingerprint: found.fingerprint,
                },
                HostKeyStatus::Unknown => SshError::UnknownHostKey {
                    fingerprint: found.fingerprint,
                    algorithm: found.algorithm,
                    public_key: found.public_key.unwrap_or_default(),
                },
            },
            Expected::Unknown => SshError::UnknownHostKey {
                fingerprint: found.fingerprint,
                algorithm: found.algorithm,
                public_key: found.public_key.unwrap_or_default(),
            },
        };
        if let Ok(mut slot) = self.rejection.lock() {
            *slot = Some(rejection);
        }
        Ok(false)
    }
}

/// The algorithm name of a server key, such as `ssh-ed25519`; a certificate's is its key's.
fn key_algorithm(key: &PublicKeyOrCertificate) -> String {
    match key {
        PublicKeyOrCertificate::PublicKey { key, .. } => key.algorithm().as_str().to_owned(),
        PublicKeyOrCertificate::Certificate(certificate) => {
            certificate.public_key().algorithm().as_str().to_owned()
        }
    }
}

/// A running remote shell. Dropping it closes the connection.
pub struct SshSession {
    commands: UnboundedSender<Command>,
    subsystems: UnboundedSender<SubsystemRequest>,
    /// Dropping this stops the connection, even during a stalled write.
    _closed: oneshot::Sender<()>,
}

async fn authenticate(
    handle: &mut Handle<Client>,
    user: &str,
    auth: &SshAuth,
    prompter: Option<&Prompter>,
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
        SshAuth::Agent { source } => {
            if agent_login(handle, user, source).await? {
                return Ok(());
            }
            return Err(SshError::AuthFailed);
        }
        SshAuth::Interactive => {
            if keyboard_interactive(handle, user, None, prompter).await? {
                return Ok(());
            }
            return Err(SshError::AuthFailed);
        }
    };
    if result.success() {
        return Ok(());
    }
    // Many servers (PAM) ask for the password through keyboard-interactive instead, and some
    // ask for a second factor such as a one-time code.
    let password = match auth {
        SshAuth::Password(password) => Some(password.as_str()),
        _ => None,
    };
    if (password.is_some() || prompter.is_some())
        && keyboard_interactive(handle, user, password, prompter).await?
    {
        return Ok(());
    }
    Err(SshError::AuthFailed)
}

/// Keyboard-interactive with the saved password: every hidden prompt that asks for a password
/// gets it. Prompts asking for anything else, such as a one-time code, end the attempt.
async fn keyboard_interactive(
    handle: &mut Handle<Client>,
    user: &str,
    password: Option<&str>,
    prompter: Option<&Prompter>,
) -> Result<bool, SshError> {
    use russh::client::KeyboardInteractiveAuthResponse as Reply;
    let connect = |error: russh::Error| SshError::Connect(error.to_string());
    let mut reply = handle
        .authenticate_keyboard_interactive_start(user, None::<String>)
        .await
        .map_err(connect)?;
    // The saved password answers one hidden password prompt; the rest go to the prompter.
    let mut password = password;
    for _ in 0..8 {
        match reply {
            Reply::Success => return Ok(true),
            Reply::Failure { .. } => return Ok(false),
            Reply::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                let hidden_password = |prompt: &russh::client::Prompt| {
                    !prompt.echo && prompt.prompt.to_lowercase().contains("password")
                };
                let answers: Vec<String> = if prompts.is_empty() {
                    Vec::new()
                } else if let Some(saved) = password.filter(|_| prompts.iter().all(hidden_password))
                {
                    password = None;
                    prompts.iter().map(|_| saved.to_owned()).collect()
                } else if let Some(prompter) = prompter {
                    let request = PromptRequest {
                        name,
                        instructions,
                        prompts: prompts
                            .iter()
                            .map(|prompt| (prompt.prompt.clone(), prompt.echo))
                            .collect(),
                    };
                    match prompter(request).await {
                        Ok(Some(answers)) if answers.len() == prompts.len() => {
                            answers.iter().map(|answer| answer.to_string()).collect()
                        }
                        _ => return Err(SshError::Cancelled),
                    }
                } else {
                    return Ok(false);
                };
                reply = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(connect)?;
            }
        }
    }
    Ok(false)
}

/// Counts the server questions waiting for the user, so the connection timeout stops while one
/// is on screen: a one-time code typed after 15 seconds still logs in.
#[derive(Clone, Default)]
struct PromptClock(Arc<AtomicUsize>);

/// Marks one question as waiting until dropped.
struct Waiting(Arc<AtomicUsize>);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl PromptClock {
    fn hold(&self) -> Waiting {
        self.0.fetch_add(1, Ordering::SeqCst);
        Waiting(self.0.clone())
    }

    fn waiting(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }

    /// Wraps the prompter of `config` and of its jump hosts so their questions hold the clock.
    fn watch(&self, config: &mut SshConfig) {
        if let Some(inner) = config.prompter.take() {
            let clock = self.clone();
            config.prompter = Some(Arc::new(move |request| {
                let answers = inner(request);
                let Ok(runtime) = tokio::runtime::Handle::try_current() else {
                    return answers;
                };
                let (reply, waiting) = prompt_reply();
                let held = clock.hold();
                runtime.spawn(async move {
                    let _held = held;
                    if let Ok(answers) = answers.await {
                        let _ = reply.send(answers);
                    }
                });
                waiting
            }));
        }
        if let Some(jump) = config.jump.as_mut() {
            self.watch(&mut jump.config);
        }
    }

    /// Resolves once `limit` has passed with no question waiting.
    async fn deadline(&self, limit: Duration) {
        let mut spent = Duration::ZERO;
        let mut last = tokio::time::Instant::now();
        while spent < limit {
            tokio::time::sleep(CANCEL_POLL).await;
            let now = tokio::time::Instant::now();
            if !self.waiting() {
                spent += now - last;
            }
            last = now;
        }
    }
}

/// Opens the transport to `config.target`: a TCP connection, or a `direct-tcpip` channel of the
/// jump host. Errors from the host key check come back through `rejection`.
async fn transport(
    config: &SshConfig,
    mut handler: Client,
    cancelled: &CancelCheck,
    first: &[String],
) -> Result<Result<Handle<Client>, russh::Error>, SshError> {
    let settings = Arc::new(client_settings(first));
    let Some(jump) = &config.jump else {
        let address = (config.target.host.as_str(), config.target.port);
        return Ok(client::connect(settings, address, handler).await);
    };
    let expected = Expected::from_store(&jump.known, &jump.config.target);
    let hop = authenticated(&jump.config, expected, cancelled).await?;
    let channel = hop
        .channel_open_direct_tcpip(
            config.target.host.as_str(),
            u32::from(config.target.port),
            "127.0.0.1",
            0,
        )
        .await
        .map_err(|error| SshError::Connect(format!("through the jump host: {error}")))?;
    let stream = channel.into_stream();
    handler.hop = Some(hop);
    Ok(client::connect_stream(settings, stream, handler).await)
}

/// Connects and logs in. Boxed, since a jump host connects through this function too.
fn authenticated<'a>(
    config: &'a SshConfig,
    expected: Expected,
    cancelled: &'a CancelCheck,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<Handle<Client>, SshError>> + Send + 'a>,
> {
    Box::pin(async move {
        let rejection = Arc::new(Mutex::new(None));
        let remote_targets: RemoteTargets = Arc::default();
        if let Ok(mut targets) = remote_targets.lock() {
            for forward in config.forwards.iter().filter(|forward| forward.remote) {
                targets.insert(
                    u32::from(forward.bind_port),
                    (forward.target_host.clone(), forward.target_port),
                );
            }
        }
        let first = expected.algorithms();
        let handler = Client {
            expected,
            rejection: rejection.clone(),
            remote_targets,
            agent: config.agent_forward.clone(),
            hop: None,
            x11: config.x11.clone(),
        };
        let mut handle = match transport(config, handler, cancelled, &first).await? {
            Ok(handle) => handle,
            Err(error) => {
                let rejected = rejection.lock().ok().and_then(|mut slot| slot.take());
                return Err(rejected.unwrap_or_else(|| SshError::Connect(error.to_string())));
            }
        };
        // Last check before any credential leaves this machine.
        if cancelled() {
            return Err(SshError::Cancelled);
        }
        authenticate(
            &mut handle,
            &config.target.user,
            &config.auth,
            config.prompter.as_ref(),
        )
        .await?;
        Ok(handle)
    })
}

async fn establish(
    config: &SshConfig,
    expected: Expected,
    cancelled: &CancelCheck,
) -> Result<(Handle<Client>, russh::Channel<client::Msg>), SshError> {
    let handle = authenticated(config, expected, cancelled).await?;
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
    if config.agent_forward.is_some() {
        // As OpenSSH: a server without agent forwarding just does not use it.
        let _ = channel.agent_forward(false).await;
    }
    if let Some(display) = &config.x11 {
        // As OpenSSH: a server without X11 forwarding keeps the session without it.
        let _ = channel
            .request_x11(
                false,
                false,
                crate::x11::PROTOCOL,
                display.fake_hex(),
                display.screen,
            )
            .await;
    }
    match &config.command {
        Some(command) => channel.exec(true, command.as_bytes()).await,
        None => channel.request_shell(true).await,
    }
    .map_err(connect)?;
    Ok((handle, channel))
}

async fn pump(
    handle: Handle<Client>,
    channel: russh::Channel<client::Msg>,
    sink: &dyn PtySink,
    mut commands: UnboundedReceiver<Command>,
    mut subsystems: UnboundedReceiver<SubsystemRequest>,
    mut closed: oneshot::Receiver<()>,
) {
    let (mut reader, writer) = channel.split();
    // Writing runs apart from reading, so a server echoing a large paste cannot deadlock it.
    let mut writing = tokio::spawn(async move {
        while let Some(command) = commands.recv().await {
            match command {
                Command::Write(bytes) => {
                    if writer.data(bytes.as_slice()).await.is_err() {
                        break;
                    }
                }
                Command::Resize(cols, rows) => {
                    if let Err(error) = writer
                        .window_change(u32::from(cols), u32::from(rows), 0, 0)
                        .await
                    {
                        tracing::warn!(%error, "failed to resize the remote terminal");
                    }
                }
            }
        }
    });
    let mut code = None;
    loop {
        tokio::select! {
            _ = &mut closed => break,
            _ = &mut writing => break,
            Some((kind, reply)) = subsystems.recv() => {
                let _ = reply.send(open_channel(&handle, &kind).await);
            }
            message = reader.wait() => match message {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => sink.output(&data),
                Some(ChannelMsg::ExitStatus { exit_status }) => code = i32::try_from(exit_status).ok(),
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            },
        }
    }
    writing.abort();
    let goodbye = handle.disconnect(Disconnect::ByApplication, "", "en");
    let _ = tokio::time::timeout(DISCONNECT_TIMEOUT, goodbye).await;
    sink.exited(code);
}

/// Opens a new channel of an authenticated connection.
async fn open_channel(handle: &Handle<Client>, kind: &ChannelKind) -> Result<SshStream, SshError> {
    let connect = |error: russh::Error| SshError::Connect(error.to_string());
    if let ChannelKind::DirectTcpip(host, port, origin, origin_port) = kind {
        let channel = handle
            .channel_open_direct_tcpip(
                host.as_str(),
                u32::from(*port),
                origin.as_str(),
                u32::from(*origin_port),
            )
            .await
            .map_err(connect)?;
        return Ok(channel.into_stream());
    }
    let channel = handle.channel_open_session().await.map_err(connect)?;
    match kind {
        ChannelKind::Subsystem(name) => channel.request_subsystem(true, name.as_str()).await,
        ChannelKind::Exec(command) => channel.exec(true, command.as_str()).await,
        ChannelKind::DirectTcpip(..) => Ok(()),
    }
    .map_err(connect)?;
    Ok(channel.into_stream())
}

/// Accepts local connections for one forward and carries each over a new SSH channel. Ends with
/// the session's runtime.
async fn forward_local(
    forward: LocalForward,
    requests: UnboundedSender<SubsystemRequest>,
    sink_note: std::sync::mpsc::Sender<String>,
) {
    let listener = match tokio::net::TcpListener::bind((
        forward.bind_host.as_str(),
        forward.bind_port,
    ))
    .await
    {
        Ok(listener) => listener,
        Err(error) => {
            let _ = sink_note.send(format!(
                "Port forwarding {}:{} failed: {error}",
                forward.bind_host, forward.bind_port
            ));
            return;
        }
    };
    loop {
        let Ok((mut socket, origin)) = listener.accept().await else {
            return;
        };
        let requests = requests.clone();
        let forward = forward.clone();
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let target = if forward.dynamic {
                socks5_target(&mut socket).await
            } else {
                Some((forward.target_host.clone(), forward.target_port))
            };
            let Some((host, port)) = target else {
                return;
            };
            let (reply, answer) = oneshot::channel();
            let kind = ChannelKind::DirectTcpip(host, port, origin.ip().to_string(), origin.port());
            if requests.send((kind, reply)).is_err() {
                return;
            }
            match answer.await {
                Ok(Ok(mut stream)) => {
                    if forward.dynamic
                        && socket
                            .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
                            .await
                            .is_err()
                    {
                        return;
                    }
                    let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                }
                _ if forward.dynamic => {
                    // "Host unreachable".
                    let _ = socket.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).await;
                }
                _ => {}
            }
        });
    }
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
    let expected = Expected::from_store(known, &config.target);
    let mut config = config.clone();
    let clock = PromptClock::default();
    clock.watch(&mut config);
    let opened = async {
        let never: CancelCheck = Arc::new(|| false);
        let handle = authenticated(&config, expected, &never).await?;
        let connect = |error: russh::Error| SshError::Connect(error.to_string());
        let channel = handle.channel_open_session().await.map_err(connect)?;
        channel
            .request_subsystem(true, name)
            .await
            .map_err(connect)?;
        Ok::<_, SshError>((SshConnection { _handle: handle }, channel.into_stream()))
    };
    tokio::select! {
        () = clock.deadline(CONNECT_TIMEOUT) => Err(SshError::Timeout),
        opened = opened => opened,
    }
}

/// Reads a server's key. No credentials are sent. Blocks, so call it off the UI thread.
///
/// # Errors
/// Returns [`SshError`] if the server cannot be reached.
pub fn probe_host_key(host: &str, port: u16) -> Result<HostKey, SshError> {
    probe_host_key_via(None, &KnownHosts::in_memory(), host, port)
}

/// Like [`probe_host_key`], reaching the server through `jump` when given. The jump host logs
/// in first, with its own trusted key; the target receives no credentials. The algorithms of
/// the keys `known` keeps for the server are asked for first, as the connection does.
///
/// # Errors
/// Returns [`SshError`] if a server cannot be reached or the jump host refuses the login.
pub fn probe_host_key_via(
    jump: Option<&JumpHost>,
    known: &KnownHosts,
    host: &str,
    port: u16,
) -> Result<HostKey, SshError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| SshError::Connect(error.to_string()))?;
    runtime.block_on(async {
        let rejection = Arc::new(Mutex::new(None));
        let handler = Client {
            expected: Expected::Unknown,
            rejection: rejection.clone(),
            remote_targets: Arc::default(),
            agent: None,
            hop: None,
            x11: None,
        };
        let never: CancelCheck = Arc::new(|| false);
        let probe = SshConfig {
            target: SshTarget {
                host: host.to_owned(),
                port,
                user: String::new(),
            },
            auth: SshAuth::Password(Zeroizing::new(String::new())),
            cols: 0,
            rows: 0,
            forwards: Vec::new(),
            agent_forward: None,
            x11: None,
            prompter: None,
            command: None,
            jump: jump.map(|jump| {
                Box::new(JumpHost {
                    config: jump.config.clone(),
                    known: jump.known.clone(),
                })
            }),
        };
        let first: Vec<String> = known
            .algorithms(host, port)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let outcome =
            tokio::time::timeout(CONNECT_TIMEOUT, transport(&probe, handler, &never, &first))
                .await
                .map_err(|_| SshError::Timeout)??;
        let rejected = rejection.lock().ok().and_then(|mut slot| slot.take());
        match (rejected, outcome) {
            (
                Some(SshError::UnknownHostKey {
                    fingerprint,
                    algorithm,
                    public_key,
                }),
                _,
            ) => Ok(HostKey {
                algorithm,
                fingerprint,
                public_key: (!public_key.is_empty()).then_some(public_key),
            }),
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
        Self::connect_cancellable(config, known, sink, Arc::new(|| false))
    }

    /// Like [`SshSession::connect`], stopping as soon as `cancelled` returns true.
    ///
    /// # Errors
    /// Also returns [`SshError::Cancelled`]. No credential is sent after cancellation is seen.
    pub fn connect_cancellable(
        config: SshConfig,
        known: &KnownHosts,
        sink: impl PtySink,
        cancelled: CancelCheck,
    ) -> Result<Self, SshError> {
        let expected = Expected::from_store(known, &config.target);
        let mut config = config;
        let clock = PromptClock::default();
        clock.watch(&mut config);
        let (commands, receiver) = unbounded_channel();
        let (subsystems, requests) = unbounded_channel();
        let forward_requests = subsystems.clone();
        let forwards = config.forwards.clone();
        let (notes, notes_rx) = std::sync::mpsc::channel::<String>();
        let (ready, started) = std::sync::mpsc::channel();
        let (closed, closed_rx) = oneshot::channel();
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
                    let attempt = establish(&config, expected, &cancelled);
                    let watcher = async {
                        while !cancelled() {
                            tokio::time::sleep(CANCEL_POLL).await;
                        }
                    };
                    // The time a server question waits for the user does not count.
                    let opened = tokio::select! {
                        biased;
                        () = watcher => Ok(Err(SshError::Cancelled)),
                        () = clock.deadline(CONNECT_TIMEOUT) => Err(SshError::Timeout),
                        result = attempt => Ok(result),
                    };
                    drop(config);
                    match opened {
                        Ok(Ok((handle, channel))) => {
                            if ready.send(Ok(())).is_ok() {
                                for forward in forwards.iter().filter(|forward| forward.remote) {
                                    if let Err(error) = handle
                                        .tcpip_forward(
                                            forward.bind_host.as_str(),
                                            u32::from(forward.bind_port),
                                        )
                                        .await
                                    {
                                        let _ = notes.send(format!(
                                            "Remote port forwarding {}:{} failed: {error}",
                                            forward.bind_host, forward.bind_port
                                        ));
                                    }
                                }
                                for forward in
                                    forwards.into_iter().filter(|forward| !forward.remote)
                                {
                                    tokio::spawn(forward_local(
                                        forward,
                                        forward_requests.clone(),
                                        notes.clone(),
                                    ));
                                }
                                drop(forward_requests);
                                // Failures to open a forwarded port are shown in the terminal.
                                tokio::time::sleep(Duration::from_millis(50)).await;
                                for note in notes_rx.try_iter() {
                                    sink.output(format!("\r\n{note}\r\n").as_bytes());
                                }
                                pump(handle, channel, &sink, receiver, requests, closed_rx).await;
                            }
                        }
                        Ok(Err(error)) | Err(error) => {
                            let _ = ready.send(Err(error));
                        }
                    }
                });
            })
            .map_err(|error| SshError::Connect(error.to_string()))?;
        started
            .recv()
            .map_err(|_| SshError::Connect("the connection thread stopped".to_owned()))??;
        Ok(Self {
            commands,
            subsystems,
            _closed: closed,
        })
    }

    /// Queues input for the remote shell without blocking.
    pub fn write(&self, bytes: Vec<u8>) {
        let _ = self.commands.send(Command::Write(bytes));
    }

    /// Resizes the remote terminal.
    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.commands.send(Command::Resize(cols, rows));
    }

    /// Opens a subsystem such as `sftp` on this session's connection, without a new login,
    /// as Tabby's SFTP panel does. Blocks, so call it off the UI thread.
    ///
    /// # Errors
    /// Returns an error if the connection is closed or the server refuses the subsystem.
    pub fn open_subsystem(&self, name: &str) -> Result<SshStream, SshError> {
        self.open_channel(ChannelKind::Subsystem(name.to_owned()))
    }

    /// Runs `command` on a new channel of this session's connection. The stream carries its
    /// standard input and output. Blocks, so call it off the UI thread.
    ///
    /// # Errors
    /// Returns an error if the connection is closed or the server refuses the command.
    pub fn exec(&self, command: &str) -> Result<SshStream, SshError> {
        self.open_channel(ChannelKind::Exec(command.to_owned()))
    }

    /// [`SshSession::exec`] for async code: it waits without blocking the thread, so a caller
    /// can bound the wait with a timeout on a stalled connection.
    ///
    /// # Errors
    /// Returns an error if the connection is closed or the server refuses the command.
    pub async fn exec_async(&self, command: &str) -> Result<SshStream, SshError> {
        let closed = || SshError::Connect("the connection is closed".to_owned());
        let (reply, answer) = oneshot::channel();
        self.subsystems
            .send((ChannelKind::Exec(command.to_owned()), reply))
            .map_err(|_| closed())?;
        answer.await.map_err(|_| closed())?
    }

    fn open_channel(&self, kind: ChannelKind) -> Result<SshStream, SshError> {
        let closed = || SshError::Connect("the connection is closed".to_owned());
        let (reply, answer) = oneshot::channel();
        self.subsystems.send((kind, reply)).map_err(|_| closed())?;
        answer.blocking_recv().map_err(|_| closed())?
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn run<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn the_deadline_stops_while_a_question_waits() {
        run(async {
            let clock = PromptClock::default();
            let held = clock.hold();
            let limit = Duration::from_millis(100);
            let waited = tokio::select! {
                () = clock.deadline(limit) => false,
                () = tokio::time::sleep(Duration::from_millis(400)) => true,
            };
            assert!(
                waited,
                "the deadline ran out while the question was on screen"
            );
            drop(held);
            let started = std::time::Instant::now();
            clock.deadline(limit).await;
            assert!(started.elapsed() < Duration::from_secs(2));
        });
    }

    #[test]
    fn a_watched_prompter_holds_the_clock_until_answered() {
        run(async {
            let (send, answer) = oneshot::channel::<oneshot::Sender<_>>();
            let send = Arc::new(Mutex::new(Some(send)));
            let prompter: Prompter = Arc::new(move |_| {
                let (reply, answers) = prompt_reply();
                if let Some(send) = send.lock().unwrap().take() {
                    let _ = send.send(reply);
                }
                answers
            });
            let mut config = SshConfig {
                target: SshTarget {
                    host: "host".to_owned(),
                    port: 22,
                    user: "user".to_owned(),
                },
                auth: SshAuth::Interactive,
                cols: 80,
                rows: 24,
                forwards: Vec::new(),
                agent_forward: None,
                jump: None,
                x11: None,
                prompter: Some(prompter),
                command: None,
            };
            let clock = PromptClock::default();
            clock.watch(&mut config);
            let request = PromptRequest {
                name: String::new(),
                instructions: String::new(),
                prompts: vec![("Code: ".to_owned(), true)],
            };
            let answers = (config.prompter.unwrap())(request);
            assert!(clock.waiting());
            let reply = answer.await.unwrap();
            reply
                .send(Some(vec![Zeroizing::new("42".to_owned())]))
                .unwrap();
            let answers = answers.await.unwrap().unwrap();
            assert_eq!(answers[0].as_str(), "42");
            tokio::task::yield_now().await;
            assert!(!clock.waiting());
        });
    }

    #[test]
    fn trusted_key_algorithms_are_asked_first() {
        let settings = client_settings(&["ecdsa-sha2-nistp256".to_owned()]);
        assert_eq!(settings.preferred.key[0].as_str(), "ecdsa-sha2-nistp256");
        assert_eq!(
            settings.preferred.key.len(),
            client::Config::default().preferred.key.len()
        );
        let rsa = client_settings(&["ssh-rsa".to_owned()]);
        assert!(rsa.preferred.key[0].as_str().contains("rsa"));
        assert_eq!(
            client_settings(&[]).preferred.key[0].as_str(),
            client::Config::default().preferred.key[0].as_str()
        );
    }
}
