//! SSH client against an in-process server.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::unused_async_trait_impl,
    clippy::naive_bytecount,
    clippy::option_option,
    clippy::semicolon_if_nothing_returned
)]

use dt_mod_ssh::{
    AgentSource, HostKey, HostKeyStatus, JumpHost, KnownHosts, LocalForward, PromptRequest,
    Prompter, SshAuth, SshConfig, SshError, SshSession, SshTarget, WINDOWS_OPENSSH_PIPE,
    choose_agent, probe_host_key_via,
};
#[cfg(unix)]
use dt_mod_ssh::{X11Display, X11Target};
use dt_pty::PtySink;
use russh::keys::ssh_key::{Algorithm, HashAlg, LineEnding};
use russh::keys::{PrivateKey, PublicKey, PublicKeyBase64};
use russh::server::{Auth, ChannelOpenHandle, Msg, PublicKeyOffer, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

#[derive(Default)]
struct Shared {
    auth_attempts: AtomicUsize,
    /// Forwarded channels relay their bytes and are never echoed.
    forwarded: Mutex<Vec<ChannelId>>,
    sizes: Mutex<Vec<(u32, u32)>>,
    client_key: Mutex<Option<PublicKey>>,
    /// Opens an agent channel after the shell starts and asks it for identities.
    open_agent: std::sync::atomic::AtomicBool,
    agent_requested: std::sync::atomic::AtomicBool,
    /// The agent's first reply type (12 is the identities answer), or 0 when refused.
    agent_answer: Mutex<Option<u8>>,
    /// Opens an X11 channel after the shell starts, as an X client on the server would.
    open_x11: std::sync::atomic::AtomicBool,
    /// The cookie of the client's `x11-req`, in hex.
    x11_cookie: Mutex<Option<String>>,
    /// What came back through the X11 channel, or "refused".
    x11_reply: Mutex<Option<String>>,
    otp_round: AtomicUsize,
    /// Commands of `exec` requests, and whether a shell was asked for.
    execs: Mutex<Vec<String>>,
    shell_requested: std::sync::atomic::AtomicBool,
}

#[derive(Clone)]
struct Server(Arc<Shared>);

impl russh::server::Handler for Server {
    type Error = russh::Error;

    /// User `pam` logs in only through keyboard-interactive, as PAM servers often require.
    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _: &str,
        response: Option<russh::server::Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        if user == "otp" {
            // Two rounds: the password, then a one-time code shown as typed.
            let round = self.0.otp_round.fetch_add(1, Ordering::SeqCst);
            let first = response.and_then(|mut answers| answers.next());
            return Ok(match (round, first.as_deref()) {
                (0, None) => Auth::Partial {
                    name: "".into(),
                    instructions: "".into(),
                    prompts: vec![("Password: ".into(), false)].into(),
                },
                (1, Some(b"pw")) => Auth::Partial {
                    name: "".into(),
                    instructions: "Two-factor login".into(),
                    prompts: vec![("Verification code: ".into(), true)].into(),
                },
                (2, Some(b"123456")) => Auth::Accept,
                _ => Auth::reject(),
            });
        }
        if user != "pam" {
            return Ok(Auth::reject());
        }
        match response {
            None => Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            }),
            Some(mut answers) => {
                if answers.next().as_deref() == Some(b"pw".as_slice()) {
                    Ok(Auth::Accept)
                } else {
                    Ok(Auth::reject())
                }
            }
        }
    }

    /// Remote forwarding: the server listens and opens a channel to the client per connection.
    async fn tcpip_forward(
        &mut self,
        address: &str,
        port: &mut u32,
        session: &mut Session,
    ) -> Result<bool, Self::Error> {
        let Ok(listener) =
            tokio::net::TcpListener::bind((address.to_owned(), u16::try_from(*port).unwrap()))
                .await
        else {
            return Ok(false);
        };
        let handle = session.handle();
        let (address, port) = (address.to_owned(), *port);
        tokio::spawn(async move {
            while let Ok((mut socket, origin)) = listener.accept().await {
                let channel = handle
                    .channel_open_forwarded_tcpip(
                        address.clone(),
                        port,
                        origin.ip().to_string(),
                        u32::from(origin.port()),
                    )
                    .await;
                if let Ok(channel) = channel {
                    tokio::spawn(async move {
                        let mut stream = channel.into_stream();
                        let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                    });
                }
            }
        });
        Ok(true)
    }

    /// Port forwarding: the server connects to the target and relays bytes.
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        let address = format!("{host}:{port}");
        self.0.forwarded.lock().unwrap().push(channel.id());
        reply.accept().await;
        tokio::spawn(async move {
            if let Ok(mut target) = tokio::net::TcpStream::connect(address).await {
                let mut stream = channel.into_stream();
                let _ = tokio::io::copy_bidirectional(&mut stream, &mut target).await;
            }
        });
        Ok(())
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.0.auth_attempts.fetch_add(1, Ordering::SeqCst);
        if user == "dusk" && password == "pw" {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        _: PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }

    async fn auth_publickey(
        &mut self,
        _: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.0.auth_attempts.fetch_add(1, Ordering::SeqCst);
        if self.0.client_key.lock().unwrap().as_ref() == Some(key.public_key) {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        drop(channel);
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _: &str,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.0.sizes.lock().unwrap().push((cols, rows));
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.0.shell_requested.store(true, Ordering::SeqCst);
        session.channel_success(channel)?;
        session.data(channel, b"ready".to_vec())?;
        if self.0.open_x11.load(Ordering::SeqCst) {
            let (handle, shared) = (session.handle(), self.0.clone());
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                // The x11-req arrives before the shell request.
                let cookie = shared
                    .x11_cookie
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_default();
                let fake: Vec<u8> = (0..cookie.len() / 2)
                    .map(|i| u8::from_str_radix(&cookie[i * 2..i * 2 + 2], 16).unwrap())
                    .collect();
                let reply = match handle.channel_open_x11("127.0.0.1", 6010).await {
                    Ok(x11) => {
                        let mut stream = x11.into_stream();
                        // A little-endian X11 setup packet with MIT-MAGIC-COOKIE-1.
                        let mut setup = vec![b'l', 0, 11, 0, 0, 0, 18, 0, 16, 0, 0, 0];
                        setup.extend_from_slice(b"MIT-MAGIC-COOKIE-1\0\0");
                        setup.extend_from_slice(&fake);
                        stream.write_all(&setup).await.unwrap();
                        let mut answer = [0u8; 5];
                        match stream.read_exact(&mut answer).await {
                            Ok(_) => String::from_utf8_lossy(&answer).into_owned(),
                            Err(_) => "closed".to_owned(),
                        }
                    }
                    Err(_) => "refused".to_owned(),
                };
                *shared.x11_reply.lock().unwrap() = Some(reply);
            });
        }
        if self.0.open_agent.load(Ordering::SeqCst) {
            let (handle, shared) = (session.handle(), self.0.clone());
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let answer = match handle.channel_open_agent().await {
                    Ok(agent) => {
                        let mut stream = agent.into_stream();
                        // SSH_AGENTC_REQUEST_IDENTITIES, length-prefixed.
                        stream.write_all(&[0, 0, 0, 1, 11]).await.unwrap();
                        let mut reply = [0u8; 5];
                        stream.read_exact(&mut reply).await.unwrap();
                        reply[4]
                    }
                    Err(_) => 0,
                };
                *shared.agent_answer.lock().unwrap() = Some(answer);
            });
        }
        Ok(())
    }

    /// `echo hi` prints `hi` on the terminal and exits with status 0, as a shell would.
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(command).into_owned();
        self.0.execs.lock().unwrap().push(command.clone());
        session.channel_success(channel)?;
        if command == "echo hi" {
            session.data(channel, b"hi\r\n".to_vec())?;
            session.exit_status_request(channel, 0)?;
            session.eof(channel)?;
            session.close(channel)?;
        }
        Ok(())
    }

    async fn x11_request(
        &mut self,
        channel: ChannelId,
        _: bool,
        _: &str,
        cookie: &str,
        _: u32,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        *self.0.x11_cookie.lock().unwrap() = Some(cookie.to_owned());
        session.channel_success(channel)?;
        Ok(())
    }

    async fn agent_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<bool, Self::Error> {
        self.0.agent_requested.store(true, Ordering::SeqCst);
        session.channel_success(channel)?;
        Ok(true)
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.0.forwarded.lock().unwrap().contains(&channel) {
            return Ok(());
        }
        if data == b"exit" {
            session.exit_status_request(channel, 7)?;
            session.close(channel)?;
        } else {
            let mut reply = b"echo:".to_vec();
            reply.extend_from_slice(data);
            session.data(channel, reply)?;
        }
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        _: ChannelId,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.0.sizes.lock().unwrap().push((cols, rows));
        Ok(())
    }
}

struct TestServer {
    port: u16,
    fingerprint: String,
    shared: Arc<Shared>,
}

fn server() -> TestServer {
    server_with(vec![
        PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap(),
    ])
}

/// A server with several host keys; `fingerprint` is the first one's.
fn server_with(keys: Vec<PrivateKey>) -> TestServer {
    let fingerprint = keys[0]
        .public_key()
        .fingerprint(HashAlg::Sha256)
        .to_string();
    let shared = Arc::new(Shared::default());
    let state = shared.clone();
    let (port_tx, port_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let socket = tokio::net::TcpSocket::new_v4().unwrap();
            // russh, on both ends here, writes its whole outgoing buffer before it reads again.
            // A large paste echoed back then needs the socket buffers to hold what each side
            // has in flight (up to one 2 MiB channel window), or both block in a write. macOS
            // loopback buffers are too small for that; Linux autotunes them past it, and an
            // explicit size would turn its autotuning off. Real servers (OpenSSH) keep reading
            // while they write, so the client never meets this.
            #[cfg(target_os = "macos")]
            {
                socket.set_send_buffer_size(4 << 20).unwrap();
                socket.set_recv_buffer_size(4 << 20).unwrap();
            }
            socket
                .bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
                .unwrap();
            let listener = socket.listen(128).unwrap();
            port_tx.send(listener.local_addr().unwrap().port()).unwrap();
            let config = Arc::new(russh::server::Config {
                keys,
                auth_rejection_time: Duration::from_millis(1),
                auth_rejection_time_initial: Some(Duration::ZERO),
                ..Default::default()
            });
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (config, handler) = (config.clone(), Server(state.clone()));
                tokio::spawn(async move {
                    if let Ok(session) = russh::server::run_stream(config, stream, handler).await {
                        let _ = session.await;
                    }
                });
            }
        });
    });
    TestServer {
        port: port_rx.recv().unwrap(),
        fingerprint,
        shared,
    }
}

#[derive(Default)]
struct Recorder {
    output: Mutex<Vec<u8>>,
    exit: Mutex<Option<Option<i32>>>,
    changed: Condvar,
}

impl PtySink for Recorder {
    fn output(&self, bytes: &[u8]) {
        self.output.lock().unwrap().extend_from_slice(bytes);
        self.changed.notify_all();
    }

    fn exited(&self, code: Option<i32>) {
        *self.exit.lock().unwrap() = Some(code);
        self.changed.notify_all();
    }
}

impl Recorder {
    fn wait(&self, needle: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut output = self.output.lock().unwrap();
        loop {
            if String::from_utf8_lossy(&output).contains(needle) {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            output = self.changed.wait_timeout(output, left).unwrap().0;
        }
    }
}

fn config(port: u16, auth: SshAuth) -> SshConfig {
    SshConfig {
        target: SshTarget {
            host: "127.0.0.1".to_owned(),
            port,
            user: "dusk".to_owned(),
        },
        auth,
        cols: 80,
        rows: 24,
        forwards: Vec::new(),
        agent_forward: None,
        x11: None,
        jump: None,
        prompter: None,
        command: None,
    }
}

/// Waits for the test server's agent channel outcome.
fn agent_answer(server: &TestServer) -> Option<u8> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(answer) = *server.shared.agent_answer.lock().unwrap() {
            return Some(answer);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

fn password(text: &str) -> SshAuth {
    SshAuth::Password(Zeroizing::new(text.to_owned()))
}

fn trusted(server: &TestServer) -> KnownHosts {
    let mut known = KnownHosts::in_memory();
    known
        .trust("127.0.0.1", server.port, &server.fingerprint)
        .unwrap();
    known
}

#[test]
fn password_auth_and_io() {
    let server = server();
    let sink = Arc::new(Recorder::default());
    let session = SshSession::connect(
        config(server.port, password("pw")),
        &trusted(&server),
        sink.clone(),
    )
    .unwrap();
    assert!(sink.wait("ready"));
    session.write(b"hello".to_vec());
    assert!(sink.wait("echo:hello"));
}

#[test]
fn wrong_password_fails() {
    let server = server();
    let result = SshSession::connect(
        config(server.port, password("no")),
        &trusted(&server),
        Arc::new(Recorder::default()),
    );
    assert!(matches!(result, Err(SshError::AuthFailed)));
}

#[test]
fn key_auth() {
    let server = server();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    *server.shared.client_key.lock().unwrap() = Some(key.public_key().clone());
    let pem = key.to_openssh(LineEnding::LF).unwrap();
    let auth = SshAuth::Key {
        pem: Zeroizing::new(pem.to_string()),
        passphrase: None,
    };
    let sink = Arc::new(Recorder::default());
    let _session =
        SshSession::connect(config(server.port, auth), &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
}

/// An SSH agent on a temporary unix socket holding `key`, as `ssh-agent` with one identity.
#[cfg(unix)]
fn agent_with(key: &PrivateKey) -> std::path::PathBuf {
    #[derive(Clone)]
    struct Agent;
    impl russh::keys::agent::server::Agent for Agent {}
    let socket = std::env::temp_dir().join(format!(
        "dt-agent-{}-{}.sock",
        std::process::id(),
        rand::random::<u32>()
    ));
    let (ready, started) = std::sync::mpsc::channel();
    let path = socket.clone();
    let key = key.clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::UnixListener::bind(&path).unwrap();
            let accepts = futures::stream::unfold(listener, |listener| async move {
                let next = listener.accept().await.map(|(stream, _)| stream);
                Some((next, listener))
            });
            let served = tokio::spawn(russh::keys::agent::server::serve(Box::pin(accepts), Agent));
            let mut client = russh::keys::agent::client::AgentClient::connect_uds(&path)
                .await
                .unwrap();
            client.add_identity(&key, &[]).await.unwrap();
            ready.send(()).unwrap();
            let _ = served.await;
        });
    });
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    socket
}

#[test]
#[cfg(unix)]
fn agent_auth_logs_in() {
    let server = server();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    *server.shared.client_key.lock().unwrap() = Some(key.public_key().clone());
    let socket = agent_with(&key);
    let sink = Arc::new(Recorder::default());
    let _session = SshSession::connect(
        config(
            server.port,
            SshAuth::Agent {
                source: AgentSource::Socket(socket),
            },
        ),
        &trusted(&server),
        sink.clone(),
    )
    .unwrap();
    assert!(sink.wait("ready"));
    assert_eq!(server.shared.auth_attempts.load(Ordering::SeqCst), 1);
}

#[test]
fn connects_through_a_jump_host() {
    let (jump, target) = (server(), server());
    let mut config = config(target.port, password("pw"));
    config.jump = Some(Box::new(JumpHost {
        config: self::config(jump.port, password("pw")),
        known: trusted(&jump),
    }));
    let sink = Arc::new(Recorder::default());
    let _session = SshSession::connect(config, &trusted(&target), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    assert_eq!(jump.shared.auth_attempts.load(Ordering::SeqCst), 1);
    assert_eq!(target.shared.auth_attempts.load(Ordering::SeqCst), 1);
    // The target was reached through the jump host's direct-tcpip channel.
    assert_eq!(jump.shared.forwarded.lock().unwrap().len(), 1);
}

#[test]
fn target_key_is_probed_through_the_jump_host() {
    let (jump, target) = (server(), server());
    let hop = JumpHost {
        config: config(jump.port, password("pw")),
        known: trusted(&jump),
    };
    let key = probe_host_key_via(
        Some(&hop),
        &KnownHosts::in_memory(),
        "127.0.0.1",
        target.port,
    )
    .unwrap();
    assert_eq!(key.fingerprint, target.fingerprint);
    assert_eq!(target.shared.auth_attempts.load(Ordering::SeqCst), 0);
}

#[test]
fn unknown_jump_host_key_is_refused() {
    let (jump, target) = (server(), server());
    let mut config = config(target.port, password("pw"));
    config.jump = Some(Box::new(JumpHost {
        config: self::config(jump.port, password("pw")),
        known: KnownHosts::in_memory(),
    }));
    let result = SshSession::connect(config, &trusted(&target), Arc::new(Recorder::default()));
    assert!(
        matches!(result, Err(SshError::UnknownHostKey { .. })),
        "{:?}",
        result.err()
    );
    assert_eq!(jump.shared.auth_attempts.load(Ordering::SeqCst), 0);
}

#[test]
#[cfg(unix)]
fn forwarded_agent_answers_the_server() {
    let server = server();
    server.shared.open_agent.store(true, Ordering::SeqCst);
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let mut config = config(server.port, password("pw"));
    config.agent_forward = Some(AgentSource::Socket(agent_with(&key)));
    let sink = Arc::new(Recorder::default());
    let _session = SshSession::connect(config, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    assert_eq!(agent_answer(&server), Some(12));
    assert!(server.shared.agent_requested.load(Ordering::SeqCst));
}

#[test]
fn agent_channel_refused_when_off() {
    let server = server();
    server.shared.open_agent.store(true, Ordering::SeqCst);
    let sink = Arc::new(Recorder::default());
    let _session = SshSession::connect(
        config(server.port, password("pw")),
        &trusted(&server),
        sink.clone(),
    )
    .unwrap();
    assert!(sink.wait("ready"));
    assert_eq!(agent_answer(&server), Some(0));
    assert!(!server.shared.agent_requested.load(Ordering::SeqCst));
}

/// A local X server on a unix socket: records the setup packet and answers "X11OK".
#[cfg(unix)]
fn fake_x_server() -> (std::path::PathBuf, Arc<Mutex<Vec<u8>>>) {
    use std::io::{Read, Write};
    let socket = std::env::temp_dir().join(format!(
        "dt-x11-{}-{}.sock",
        std::process::id(),
        rand::random::<u32>()
    ));
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let received = Arc::new(Mutex::new(Vec::new()));
    let seen = received.clone();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut setup = [0u8; 48];
            stream.read_exact(&mut setup).unwrap();
            seen.lock().unwrap().extend_from_slice(&setup);
            stream.write_all(b"X11OK").unwrap();
        }
    });
    (socket, received)
}

fn x11_reply(server: &TestServer) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(reply) = server.shared.x11_reply.lock().unwrap().clone() {
            return Some(reply);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

#[test]
#[cfg(unix)]
fn x11_channel_reaches_local_display() {
    let server = server();
    server.shared.open_x11.store(true, Ordering::SeqCst);
    let (socket, received) = fake_x_server();
    let display = X11Display {
        target: X11Target::Unix(socket),
        screen: 0,
        cookie: Some(vec![7; 16]),
        fake_cookie: [9; 16],
    };
    let mut config = config(server.port, password("pw"));
    config.x11 = Some(display);
    let sink = Arc::new(Recorder::default());
    let _session = SshSession::connect(config, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    assert_eq!(x11_reply(&server).as_deref(), Some("X11OK"));
    // The server saw only the fake cookie; the display got the real one.
    assert_eq!(
        server.shared.x11_cookie.lock().unwrap().as_deref(),
        Some("09".repeat(16).as_str())
    );
    let setup = received.lock().unwrap().clone();
    assert_eq!(&setup[12..30], b"MIT-MAGIC-COOKIE-1");
    assert_eq!(&setup[32..48], &[7; 16]);
}

#[test]
fn x11_channel_refused_when_off() {
    let server = server();
    server.shared.open_x11.store(true, Ordering::SeqCst);
    let sink = Arc::new(Recorder::default());
    let _session = SshSession::connect(
        config(server.port, password("pw")),
        &trusted(&server),
        sink.clone(),
    )
    .unwrap();
    assert!(sink.wait("ready"));
    assert_eq!(x11_reply(&server).as_deref(), Some("refused"));
}

/// Answers "123456" to the code prompt and records what it was asked.
fn otp_prompter(asked: Arc<Mutex<Vec<(String, bool)>>>) -> Prompter {
    Arc::new(move |request: PromptRequest| {
        let (reply, answer) = tokio::sync::oneshot::channel();
        asked
            .lock()
            .unwrap()
            .extend(request.prompts.iter().cloned());
        let answers = request
            .prompts
            .iter()
            .map(|(prompt, _)| {
                Zeroizing::new(
                    if prompt.contains("code") {
                        "123456"
                    } else {
                        "pw"
                    }
                    .to_owned(),
                )
            })
            .collect();
        let _ = reply.send(Some(answers));
        answer
    })
}

fn otp_config(port: u16, auth: SshAuth, prompter: Option<Prompter>) -> SshConfig {
    let mut config = config(port, auth);
    "otp".clone_into(&mut config.target.user);
    config.prompter = prompter;
    config
}

#[test]
fn otp_prompt_is_answered_by_the_callback() {
    let server = server();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let config = otp_config(
        server.port,
        password("pw"),
        Some(otp_prompter(asked.clone())),
    );
    let sink = Arc::new(Recorder::default());
    let _session = SshSession::connect(config, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    // The saved password answered the first round; only the code was asked.
    assert_eq!(
        *asked.lock().unwrap(),
        [("Verification code: ".to_owned(), true)]
    );
}

#[test]
fn interactive_method_asks_every_prompt() {
    let server = server();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let config = otp_config(
        server.port,
        SshAuth::Interactive,
        Some(otp_prompter(asked.clone())),
    );
    let sink = Arc::new(Recorder::default());
    let _session = SshSession::connect(config, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn unanswered_prompt_fails_the_login() {
    let server = server();
    let result = SshSession::connect(
        otp_config(server.port, password("pw"), None),
        &trusted(&server),
        Arc::new(Recorder::default()),
    );
    assert!(
        matches!(result, Err(SshError::AuthFailed)),
        "{:?}",
        result.err()
    );
}

#[test]
fn agent_choice_follows_tabby() {
    use dt_config::AgentType;
    use std::path::PathBuf;
    let env = PathBuf::from("/run/agent.sock");
    for kind in [AgentType::Auto, AgentType::Pageant, AgentType::Pipe] {
        assert_eq!(
            choose_agent(kind, None, Some(env.clone()), true, true),
            Some(AgentSource::Socket(env.clone())),
            "{kind:?}"
        );
    }
    let default_pipe = AgentSource::NamedPipe(PathBuf::from(WINDOWS_OPENSSH_PIPE));
    assert_eq!(
        choose_agent(AgentType::Auto, None, None, true, true),
        Some(default_pipe.clone())
    );
    assert_eq!(
        choose_agent(AgentType::Auto, None, None, false, true),
        Some(AgentSource::Pageant)
    );
    assert_eq!(
        choose_agent(AgentType::Auto, None, None, false, false),
        None
    );
    assert_eq!(
        choose_agent(AgentType::Pipe, Some(r"\\.\pipe\x"), None, false, false),
        Some(AgentSource::NamedPipe(PathBuf::from(r"\\.\pipe\x")))
    );
    assert_eq!(
        choose_agent(AgentType::Pipe, None, None, false, false),
        Some(default_pipe)
    );
    assert_eq!(
        choose_agent(AgentType::Pageant, None, None, false, false),
        Some(AgentSource::Pageant)
    );
}

#[test]
fn dead_agent_socket_is_reported() {
    let server = server();
    let socket = std::env::temp_dir().join("dt-agent-missing.sock");
    let result = SshSession::connect(
        config(
            server.port,
            SshAuth::Agent {
                source: AgentSource::Socket(socket),
            },
        ),
        &trusted(&server),
        Arc::new(Recorder::default()),
    );
    assert!(
        matches!(result, Err(SshError::Agent(_))),
        "{:?}",
        result.err()
    );
}

#[test]
fn resize_reaches_server() {
    let server = server();
    let sink = Arc::new(Recorder::default());
    let session = SshSession::connect(
        config(server.port, password("pw")),
        &trusted(&server),
        sink.clone(),
    )
    .unwrap();
    assert!(sink.wait("ready"));
    session.resize(132, 50);
    let deadline = Instant::now() + Duration::from_secs(3);
    while server.shared.sizes.lock().unwrap().len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*server.shared.sizes.lock().unwrap(), [(80, 24), (132, 50)]);
}

#[test]
fn exec_with_pty_runs_command() {
    let server = server();
    let sink = Arc::new(Recorder::default());
    let mut config = config(server.port, password("pw"));
    config.command = Some("echo hi".to_owned());
    let _session = SshSession::connect(config, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("hi"));
    let deadline = Instant::now() + Duration::from_secs(3);
    while sink.exit.lock().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*sink.exit.lock().unwrap(), Some(Some(0)));
    assert_eq!(*server.shared.execs.lock().unwrap(), ["echo hi"]);
    // The command runs on a terminal of the session's size, instead of the login shell.
    assert_eq!(*server.shared.sizes.lock().unwrap(), [(80, 24)]);
    assert!(!server.shared.shell_requested.load(Ordering::SeqCst));
    assert!(!String::from_utf8_lossy(&sink.output.lock().unwrap()).contains("ready"));
}

#[test]
fn exit_status_is_reported() {
    let server = server();
    let sink = Arc::new(Recorder::default());
    let session = SshSession::connect(
        config(server.port, password("pw")),
        &trusted(&server),
        sink.clone(),
    )
    .unwrap();
    assert!(sink.wait("ready"));
    session.write(b"exit".to_vec());
    let deadline = Instant::now() + Duration::from_secs(3);
    while sink.exit.lock().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*sink.exit.lock().unwrap(), Some(Some(7)));
}

#[test]
fn unknown_host_key_is_rejected_before_auth() {
    let server = server();
    let result = SshSession::connect(
        config(server.port, password("pw")),
        &KnownHosts::in_memory(),
        Arc::new(Recorder::default()),
    );
    match result {
        Err(SshError::UnknownHostKey {
            fingerprint,
            algorithm,
            public_key,
        }) => {
            assert_eq!(fingerprint, server.fingerprint);
            assert_eq!(algorithm, "ssh-ed25519");
            // The blob is the key's, ready for a full OpenSSH known_hosts line.
            let blob = russh::keys::parse_public_key_base64(&public_key).unwrap();
            assert_eq!(blob.fingerprint(HashAlg::Sha256).to_string(), fingerprint);
        }
        other => panic!("unexpected result: {:?}", other.err()),
    }
    assert_eq!(
        server.shared.auth_attempts.load(Ordering::SeqCst),
        0,
        "credentials were sent"
    );
}

#[test]
fn verification_off_accepts_any_host_key() {
    // Tabby's "Verify host keys" turned off: an unknown server is reached without asking.
    let server = server();
    let session = SshSession::connect(
        config(server.port, password("pw")),
        &KnownHosts::accept_any(),
        Arc::new(Recorder::default()),
    );
    assert!(session.is_ok(), "{:?}", session.err());
}

#[test]
fn changed_host_key_is_rejected() {
    let server = server();
    let mut known = KnownHosts::in_memory();
    known
        .trust("127.0.0.1", server.port, "SHA256:previous")
        .unwrap();
    let result = SshSession::connect(
        config(server.port, password("pw")),
        &known,
        Arc::new(Recorder::default()),
    );
    assert!(matches!(result, Err(SshError::ChangedHostKey { .. })));
    assert_eq!(
        server.shared.auth_attempts.load(Ordering::SeqCst),
        0,
        "credentials were sent"
    );
    assert!(
        known
            .trust("127.0.0.1", server.port, &server.fingerprint)
            .is_err(),
        "a changed key must not be replaced"
    );
    assert_eq!(
        known.status("127.0.0.1", server.port, &server.fingerprint),
        HostKeyStatus::Changed
    );
}

#[test]
fn known_hosts_persist() {
    let dir = std::env::temp_dir().join(format!("dt-known-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("known_hosts");
    let mut known = KnownHosts::load(&path).unwrap();
    known.trust("example.test", 22, "SHA256:abc").unwrap();
    let again = KnownHosts::load(&path).unwrap();
    assert_eq!(
        again.status("example.test", 22, "SHA256:abc"),
        HostKeyStatus::Known
    );
    assert_eq!(
        again.status("example.test", 2222, "SHA256:abc"),
        HostKeyStatus::Unknown
    );
}

#[test]
fn dropping_session_releases_sink() {
    let server = server();
    let sink = Arc::new(Recorder::default());
    let session = SshSession::connect(
        config(server.port, password("pw")),
        &trusted(&server),
        sink.clone(),
    )
    .unwrap();
    assert!(sink.wait("ready"));
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(3);
    while Arc::strong_count(&sink) > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(Arc::strong_count(&sink), 1);
}

#[test]
fn probe_reads_host_key_without_credentials() {
    let server = server();
    let key = dt_mod_ssh::probe_host_key("127.0.0.1", server.port).unwrap();
    assert_eq!(key.fingerprint, server.fingerprint);
    assert_eq!(server.shared.auth_attempts.load(Ordering::SeqCst), 0);
}

/// A server with an Ed25519 and an ECDSA key, and only its ECDSA key trusted, as after an
/// import of Tabby's known hosts: the client asks for the ECDSA key instead of reporting a
/// changed key.
#[test]
fn the_trusted_key_algorithm_is_asked_for_first() {
    let ecdsa = PrivateKey::random(
        &mut rand::rng(),
        Algorithm::Ecdsa {
            curve: russh::keys::ssh_key::EcdsaCurve::NistP256,
        },
    )
    .unwrap();
    let ecdsa_fingerprint = ecdsa.public_key().fingerprint(HashAlg::Sha256).to_string();
    let ecdsa_blob = ecdsa.public_key().public_key_base64();
    let server = server_with(vec![
        PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap(),
        ecdsa,
    ]);
    let mut known = KnownHosts::in_memory();
    let trusted = HostKey {
        algorithm: "ecdsa-sha2-nistp256".to_owned(),
        fingerprint: ecdsa_fingerprint.clone(),
        public_key: Some(ecdsa_blob),
    };
    known.trust_key("127.0.0.1", server.port, &trusted).unwrap();
    let probed = probe_host_key_via(None, &known, "127.0.0.1", server.port).unwrap();
    assert_eq!(probed, trusted);
    let session = SshSession::connect(
        config(server.port, password("pw")),
        &known,
        Arc::new(Recorder::default()),
    );
    assert!(session.is_ok(), "{:?}", session.err());
    // Without a stored key the server's Ed25519 key comes first, and is unknown, not changed.
    let unknown =
        probe_host_key_via(None, &KnownHosts::in_memory(), "127.0.0.1", server.port).unwrap();
    assert_eq!(unknown.algorithm, "ssh-ed25519");
    assert_eq!(
        known.status_of("127.0.0.1", server.port, &unknown),
        HostKeyStatus::Unknown
    );
}

#[test]
fn large_write_to_an_echoing_server_does_not_deadlock() {
    let server = server();
    let sink = Arc::new(Recorder::default());
    let session = SshSession::connect(
        config(server.port, password("pw")),
        &trusted(&server),
        sink.clone(),
    )
    .unwrap();
    assert!(sink.wait("ready"));
    let size = 4 * 1024 * 1024;
    session.write(vec![b'x'; size]);
    // Generous for slow CI runners: a deadlock shows as no progress at all, not a slow one.
    let deadline = Instant::now() + Duration::from_secs(30);
    while sink
        .output
        .lock()
        .unwrap()
        .iter()
        .filter(|byte| **byte == b'x')
        .count()
        < size
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(
        sink.output
            .lock()
            .unwrap()
            .iter()
            .filter(|byte| **byte == b'x')
            .count(),
        size
    );
}

#[test]
fn cancelled_connection_sends_no_credentials() {
    let server = server();
    let result = SshSession::connect_cancellable(
        config(server.port, password("pw")),
        &trusted(&server),
        Arc::new(Recorder::default()),
        Arc::new(|| true),
    );
    assert!(matches!(result, Err(SshError::Cancelled)));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(server.shared.auth_attempts.load(Ordering::SeqCst), 0);
}

#[test]
fn local_port_forwarding_reaches_a_service_through_the_server() {
    use std::io::{Read, Write};
    // A service only the "server side" talks to: it answers with what it received, reversed.
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let service_port = service.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut socket, _) = service.accept().unwrap();
        let mut buffer = [0; 5];
        socket.read_exact(&mut buffer).unwrap();
        buffer.reverse();
        socket.write_all(&buffer).unwrap();
    });
    let server = server();
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let local_port = free.local_addr().unwrap().port();
    drop(free);
    let sink = Arc::new(Recorder::default());
    let mut settings = config(server.port, password("pw"));
    settings.forwards = vec![LocalForward {
        bind_host: "127.0.0.1".to_owned(),
        bind_port: local_port,
        target_host: "127.0.0.1".to_owned(),
        target_port: service_port,
        dynamic: false,
        remote: false,
    }];
    let _session = SshSession::connect(settings, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    let mut client = std::net::TcpStream::connect(("127.0.0.1", local_port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    client.write_all(b"hello").unwrap();
    let mut answer = [0; 5];
    client.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"olleh");
}

#[test]
fn dynamic_forwarding_is_a_socks5_proxy_through_the_server() {
    use std::io::{Read, Write};
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let service_port = service.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut socket, _) = service.accept().unwrap();
        socket.write_all(b"hi from target").unwrap();
    });
    let server = server();
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = free.local_addr().unwrap().port();
    drop(free);
    let sink = Arc::new(Recorder::default());
    let mut settings = config(server.port, password("pw"));
    settings.forwards = vec![LocalForward {
        bind_host: "127.0.0.1".to_owned(),
        bind_port: proxy_port,
        target_host: String::new(),
        target_port: 0,
        dynamic: true,
        remote: false,
    }];
    let _session = SshSession::connect(settings, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    let mut client = std::net::TcpStream::connect(("127.0.0.1", proxy_port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    // SOCKS5: no authentication, then CONNECT to the service by domain name.
    client.write_all(&[5, 1, 0]).unwrap();
    let mut choice = [0; 2];
    client.read_exact(&mut choice).unwrap();
    assert_eq!(choice, [5, 0]);
    let name = b"localhost";
    let mut request = vec![5, 1, 0, 3, u8::try_from(name.len()).unwrap()];
    request.extend_from_slice(name);
    request.extend_from_slice(&service_port.to_be_bytes());
    client.write_all(&request).unwrap();
    let mut reply = [0; 10];
    client.read_exact(&mut reply).unwrap();
    assert_eq!(reply[1], 0, "the proxy accepted the connection");
    let mut answer = [0; 14];
    client.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"hi from target");
}

#[test]
fn remote_forwarding_reaches_a_service_on_this_machine() {
    use std::io::{Read, Write};
    // The service runs "here"; the server's port reaches it through the SSH connection.
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let service_port = service.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut socket, _) = service.accept().unwrap();
        socket.write_all(b"local service").unwrap();
    });
    let server = server();
    // Chosen after the SSH server started, so the two can never share a port.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server_side_port = free.local_addr().unwrap().port();
    drop(free);
    let sink = Arc::new(Recorder::default());
    let mut settings = config(server.port, password("pw"));
    settings.forwards = vec![LocalForward {
        bind_host: "127.0.0.1".to_owned(),
        bind_port: server_side_port,
        target_host: "127.0.0.1".to_owned(),
        target_port: service_port,
        dynamic: false,
        remote: true,
    }];
    let _session = SshSession::connect(settings, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    std::thread::sleep(Duration::from_millis(200));
    let mut client = std::net::TcpStream::connect(("127.0.0.1", server_side_port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut answer = [0; 13];
    client.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"local service");
}

#[test]
fn keyboard_interactive_answers_the_password_prompt() {
    let server = server();
    let sink = Arc::new(Recorder::default());
    let mut settings = config(server.port, password("pw"));
    settings.target.user = "pam".to_owned();
    let session = SshSession::connect(settings, &trusted(&server), sink.clone()).unwrap();
    assert!(sink.wait("ready"));
    drop(session);
    let mut wrong = config(server.port, password("nope"));
    wrong.target.user = "pam".to_owned();
    assert!(matches!(
        SshSession::connect(wrong, &trusted(&server), Arc::new(Recorder::default())),
        Err(SshError::AuthFailed)
    ));
}
