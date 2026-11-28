//! Local SSH server for UI tests. Accepts user `dusk`, password `pw`, and logs what it receives.
//! Usage: `test_server <port> <log file> [host key file]`. A key file keeps the host key across restarts.
//! The `sftp` subsystem serves the directory in `DT_SFTP_ROOT`, `/tmp/sftp-root` by default.
//! `DT_TEST_DROP_FILE` names a file: once it appears, it is removed and every open connection is
//! dropped, as a network failure would, while the server keeps running.
//! `DT_TEST_AUTHORIZED_KEY` names an OpenSSH public key file whose key may log in as `dusk`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl
)]

use russh::keys::PrivateKey;
use russh::keys::ssh_key::Algorithm;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId, Pty};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
struct Server(
    Arc<Mutex<std::fs::File>>,
    Vec<u8>,
    Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
    /// Shell channels: only these echo and log their input.
    Arc<Mutex<HashSet<ChannelId>>>,
    /// Channels that asked for a terminal: their `exec` runs on one.
    Arc<Mutex<HashSet<ChannelId>>>,
);

/// The fake cookie of the last `x11-req`, in hex.
static X11_COOKIE: Mutex<Option<String>> = Mutex::new(None);

/// Whether `key` is the one in `DT_TEST_AUTHORIZED_KEY`.
fn authorized(key: &russh::keys::PublicKey) -> bool {
    std::env::var("DT_TEST_AUTHORIZED_KEY")
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|line| russh::keys::PublicKey::from_openssh(line.trim()).ok())
        .is_some_and(|allowed| allowed.key_data() == key.key_data())
}

impl Server {
    fn log(&self, line: &str) {
        let mut file = self.0.lock().unwrap();
        writeln!(file, "{line}").unwrap();
    }
}

impl russh::server::Handler for Server {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.log("auth");
        if user == "dusk" && password == "pw" {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    /// User `otp`: keyboard-interactive with the password, then a one-time code shown as typed.
    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _: &str,
        response: Option<russh::server::Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        if user != "otp" {
            return Ok(Auth::reject());
        }
        let first = response.and_then(|mut answers| answers.next());
        Ok(match first.as_deref() {
            None => Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            },
            Some(b"pw") => Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Verification code: ".into(), true)].into(),
            },
            Some(b"123456") => {
                self.log("auth-otp");
                Auth::Accept
            }
            _ => Auth::reject(),
        })
    }

    async fn auth_publickey_offered(
        &mut self,
        user: &str,
        key: russh::server::PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(if user == "dusk" && authorized(key.public_key) {
            Auth::Accept
        } else {
            // Not "auth-...": flows count the lines starting with "auth".
            self.log("key-refused");
            Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: russh::server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let accepted = user == "dusk" && authorized(key.public_key);
        self.log(if accepted {
            "auth-key"
        } else {
            "auth-key-rejected"
        });
        Ok(if accepted {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    /// Jump host support: relays a `direct-tcpip` channel to its target and logs it.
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
        self.log(&format!("direct-tcpip {host}:{port}"));
        let address = format!("{host}:{port}");
        reply.accept().await;
        tokio::spawn(async move {
            if let Ok(mut target) = tokio::net::TcpStream::connect(address).await {
                let mut stream = channel.into_stream();
                let _ = tokio::io::copy_bidirectional(&mut stream, &mut target).await;
            }
        });
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.2.lock().unwrap().insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    /// Simulates `sudo` for the SFTP panel: the sudo password is `rootpw`.
    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(command).into_owned();
        let Some(channel) = self.2.lock().unwrap().remove(&id) else {
            return Ok(());
        };
        session.channel_success(id)?;
        let log = self.clone();
        let terminal = self.4.lock().unwrap().remove(&id);
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut stream = channel.into_stream();
            // tmux and the container CLIs, as the user's login shell would run them: on a
            // terminal when one was asked.
            let runtime = [
                "docker ", "podman ", "incus ", "lxc ", "virsh ", "pct ", "qm ",
            ]
            .iter()
            .any(|cli| command.starts_with(cli));
            if command.starts_with("tmux ")
                || command.contains("@@dt-no-tmux@@")
                || runtime
                || command.contains("@@dt-rt ")
            {
                log.log(&format!(
                    "exec{}:{command}",
                    if terminal { "-pty" } else { "" }
                ));
                run_exec(&command, terminal, stream).await;
                log.log("exec-closed");
                return;
            }
            // The stats bar's sampler: run it with the local `sh` as a login shell would, and log
            // when the client closes the channel.
            if command.contains("@@dt-stats@@") {
                log.log("stats-exec");
                stats_exec(&command, stream).await;
                log.log("stats-closed");
                return;
            }
            if command.starts_with("command -v sudo") {
                let _ = stream
                    .write_all(
                        b"DUSKTERM_SFTP=/usr/lib/openssh/sftp-server\nDUSKTERM_SUDO_PASSWORD\n",
                    )
                    .await;
                let _ = stream.shutdown().await;
                return;
            }
            if !command.starts_with("sudo -S") {
                let _ = stream.shutdown().await;
                return;
            }
            let mut line = Vec::new();
            let mut byte = [0u8; 1];
            while stream.read_exact(&mut byte).await.is_ok() && byte[0] != b'\n' {
                line.push(byte[0]);
            }
            if line != b"rootpw" {
                log.log("sudo-refused");
                let _ = stream.shutdown().await;
                return;
            }
            log.log("sudo-sftp");
            let _ = stream.write_all(b"DUSKTERM_SUDO_OK\n").await;
            let root =
                std::env::var("DT_SFTP_ROOT").unwrap_or_else(|_| "/tmp/sftp-root".to_owned());
            russh_sftp::server::run(stream, sftp::Disk::new(root.into())).await;
        });
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let channel = self.2.lock().unwrap().remove(&id);
        if let (Some(channel), "sftp") = (channel, name) {
            self.log("sftp");
            session.channel_success(id)?;
            let root =
                std::env::var("DT_SFTP_ROOT").unwrap_or_else(|_| "/tmp/sftp-root".to_owned());
            let handler = sftp::Disk::new(root.into());
            tokio::spawn(russh_sftp::server::run(channel.into_stream(), handler));
        } else {
            session.channel_failure(id)?;
        }
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.4.lock().unwrap().insert(channel);
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // Its data is handled by `data`, so the channel object is not kept.
        self.2.lock().unwrap().remove(&channel);
        self.3.lock().unwrap().insert(channel);
        session.channel_success(channel)?;
        session.data(channel, b"ssh-ok$ ".to_vec())?;
        // With X11 forwarding, play an X client: open a window channel and log the display's
        // first reply byte (1 is success).
        if let Some(cookie) = X11_COOKIE.lock().unwrap().take() {
            let (handle, server) = (session.handle(), self.clone());
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let fake: Vec<u8> = (0..cookie.len() / 2)
                    .filter_map(|i| u8::from_str_radix(cookie.get(i * 2..i * 2 + 2)?, 16).ok())
                    .collect();
                let Ok(x11) = handle.channel_open_x11("127.0.0.1", 6010).await else {
                    server.log("x11-refused");
                    return;
                };
                let mut stream = x11.into_stream();
                let mut setup = vec![b'l', 0, 11, 0, 0, 0, 18, 0, 16, 0, 0, 0];
                setup.extend_from_slice(b"MIT-MAGIC-COOKIE-1\0\0");
                setup.extend_from_slice(&fake);
                let _ = stream.write_all(&setup).await;
                let mut reply = [0u8; 1];
                match stream.read_exact(&mut reply).await {
                    Ok(_) => server.log(&format!("x11-reply {}", reply[0])),
                    Err(_) => server.log("x11-closed"),
                }
            });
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
        self.log("x11-req");
        *X11_COOKIE.lock().unwrap() = Some(cookie.to_owned());
        session.channel_success(channel)?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // SFTP channels left the map: their data belongs to the SFTP server.
        if !self.3.lock().unwrap().contains(&channel) {
            return Ok(());
        }
        self.log(&format!(
            "data:{}",
            String::from_utf8_lossy(data).escape_default()
        ));
        session.data(channel, data.to_vec())?;
        // Typing `sudo` and Enter shows a sudo password prompt.
        self.1.extend_from_slice(data);
        if self.1.ends_with(b"sudo\r") {
            session.data(channel, b"\r\n[sudo] password for dusk: ".to_vec())?;
        }
        if data.contains(&b'\r') || data.contains(&b'\n') {
            self.1.clear();
        }
        Ok(())
    }
}

/// Pipes `sh -c <command>` to the channel until the client closes it, then stops the script.
async fn stats_exec(command: &str, stream: russh::ChannelStream<Msg>) {
    let mut child = std::process::Command::new("sh");
    child
        .args(["-c", command])
        .stdin(std::process::Stdio::null());
    pipe(child, stream, false).await;
}

/// Runs `sh -c <command>` and relays its output, and its input when it is on a terminal
/// (through util-linux `script`, 100x30), until it ends or the client closes the channel.
async fn run_exec(command: &str, terminal: bool, stream: russh::ChannelStream<Msg>) {
    let mut child = if terminal {
        let mut child = std::process::Command::new("script");
        child.args([
            "-qfec",
            &format!("stty cols 100 rows 30; {command}"),
            "/dev/null",
        ]);
        child.env("TERM", "xterm-256color");
        child
    } else {
        let mut child = std::process::Command::new("sh");
        child.args(["-c", command]);
        child
    };
    child.stdin(if terminal {
        std::process::Stdio::piped()
    } else {
        std::process::Stdio::null()
    });
    pipe(child, stream, terminal).await;
}

async fn pipe(mut command: std::process::Command, stream: russh::ChannelStream<Msg>, input: bool) {
    use std::io::{Read, Write};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Ok(mut child) = command.stdout(std::process::Stdio::piped()).spawn() else {
        return;
    };
    let mut stdin = child.stdin.take().filter(|_| input);
    let mut stdout = child.stdout.take().unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(4);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(n) = stdout.read(&mut chunk) {
            if n == 0 || tx.blocking_send(chunk[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let (mut read, mut write) = tokio::io::split(stream);
    let mut buf = [0u8; 256];
    loop {
        tokio::select! {
            chunk = rx.recv() => match chunk {
                Some(chunk) if write.write_all(&chunk).await.is_ok() => {}
                _ => break,
            },
            n = read.read(&mut buf) => match n {
                Ok(n) if n > 0 => {
                    if let Some(stdin) = stdin.as_mut() {
                        let _ = stdin.write_all(&buf[..n]);
                        let _ = stdin.flush();
                    }
                }
                _ => break,
            },
        }
    }
    drop(stdin);
    // The end of the output is the end of the command for the client.
    let _ = write.shutdown().await;
    let _ = child.kill();
    let _ = child.wait();
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().expect("port").parse().expect("port");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(args.next().expect("log"))
        .unwrap();
    let state = Arc::new(Mutex::new(file));
    let key = match args.next() {
        Some(path) if std::path::Path::new(&path).exists() => {
            PrivateKey::from_openssh(std::fs::read_to_string(&path).unwrap()).unwrap()
        }
        Some(path) => {
            let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
            let pem = key
                .to_openssh(russh::keys::ssh_key::LineEnding::LF)
                .unwrap();
            std::fs::write(&path, pem.as_bytes()).unwrap();
            key
        }
        None => PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap(),
    };
    let config = Arc::new(russh::server::Config {
        keys: vec![key],
        auth_rejection_time: Duration::from_millis(1),
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap();
    let connections: Arc<Mutex<Vec<russh::server::Handle>>> = Arc::default();
    if let Ok(drop_file) = std::env::var("DT_TEST_DROP_FILE") {
        let connections = connections.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                if std::fs::remove_file(&drop_file).is_ok() {
                    let open: Vec<_> = connections.lock().unwrap().drain(..).collect();
                    for connection in open {
                        let _ = connection
                            .disconnect(
                                russh::Disconnect::ByApplication,
                                String::new(),
                                String::new(),
                            )
                            .await;
                    }
                }
            }
        });
    }
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let (config, handler) = (
            config.clone(),
            Server(
                state.clone(),
                Vec::new(),
                Arc::default(),
                Arc::default(),
                Arc::default(),
            ),
        );
        let connections = connections.clone();
        tokio::spawn(async move {
            if let Ok(session) = russh::server::run_stream(config, stream, handler).await {
                connections.lock().unwrap().push(session.handle());
                let _ = session.await;
            }
        });
    }
}

/// A small SFTP server on a real directory, for UI flows.
mod sftp {
    use russh_sftp::protocol::{
        Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, Status, StatusCode,
        Version,
    };
    use std::collections::HashMap;
    use std::fs;
    use std::io::{Read, Seek, SeekFrom, Write};
    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::PathBuf;

    pub struct Disk {
        root: PathBuf,
        files: HashMap<String, fs::File>,
        listed: HashMap<String, bool>,
        next: u64,
    }

    impl Disk {
        pub fn new(root: PathBuf) -> Self {
            Self {
                root,
                files: HashMap::new(),
                listed: HashMap::new(),
                next: 0,
            }
        }

        fn local(&self, path: &str) -> PathBuf {
            self.root.join(path.trim_start_matches('/'))
        }

        fn handle(&mut self) -> String {
            self.next += 1;
            format!("h{}", self.next)
        }
    }

    fn ok(id: u32) -> Status {
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".to_owned(),
            language_tag: "en".to_owned(),
        }
    }

    #[cfg(unix)]
    fn attrs(metadata: &fs::Metadata) -> FileAttributes {
        FileAttributes {
            size: Some(metadata.len()),
            permissions: Some(metadata.permissions().mode()),
            mtime: u32::try_from(metadata.mtime()).ok(),
            atime: u32::try_from(metadata.atime()).ok(),
            ..FileAttributes::default()
        }
    }

    /// Windows has no Unix mode or epoch times in `std`: only the size is reported.
    #[cfg(not(unix))]
    fn attrs(metadata: &fs::Metadata) -> FileAttributes {
        FileAttributes {
            size: Some(metadata.len()),
            ..FileAttributes::default()
        }
    }

    fn key(handle: &SftpHandle) -> String {
        String::from_utf8_lossy(handle.as_ref()).into_owned()
    }

    fn failed<E>(_: E) -> StatusCode {
        StatusCode::Failure
    }

    impl russh_sftp::server::Handler for Disk {
        type Error = StatusCode;

        fn unimplemented(&self) -> Self::Error {
            StatusCode::OpUnsupported
        }

        async fn init(
            &mut self,
            _: u32,
            _: std::collections::HashMap<String, String>,
        ) -> Result<Version, Self::Error> {
            Ok(Version::new())
        }

        async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
            let path = if path == "." || path.is_empty() {
                "/".to_owned()
            } else {
                path
            };
            Ok(Name {
                id,
                files: vec![File::dummy(path)],
            })
        }

        async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
            if !self.local(&path).is_dir() {
                return Err(StatusCode::NoSuchFile);
            }
            self.listed.insert(path.clone(), false);
            Ok(Handle {
                id,
                handle: path.into(),
            })
        }

        async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
            let handle = key(&handle);
            if self.listed.insert(handle.clone(), true) == Some(true) {
                return Err(StatusCode::Eof);
            }
            let mut files = Vec::new();
            for entry in fs::read_dir(self.local(&handle)).map_err(failed)? {
                let entry = entry.map_err(failed)?;
                let metadata = fs::symlink_metadata(entry.path()).map_err(failed)?;
                files.push(File::new(
                    entry.file_name().to_string_lossy(),
                    attrs(&metadata),
                ));
            }
            Ok(Name { id, files })
        }

        async fn open(
            &mut self,
            id: u32,
            path: String,
            flags: OpenFlags,
            _: FileAttributes,
        ) -> Result<Handle, Self::Error> {
            let local = self.local(&path);
            let file = if flags.contains(OpenFlags::CREATE) {
                fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(local)
            } else {
                fs::File::open(local)
            }
            .map_err(|_| StatusCode::NoSuchFile)?;
            let handle = self.handle();
            self.files.insert(handle.clone(), file);
            Ok(Handle {
                id,
                handle: handle.into(),
            })
        }

        async fn read(
            &mut self,
            id: u32,
            handle: SftpHandle,
            offset: u64,
            len: u32,
        ) -> Result<Data, Self::Error> {
            let handle = key(&handle);
            let file = self.files.get_mut(&handle).ok_or(StatusCode::Failure)?;
            file.seek(SeekFrom::Start(offset)).map_err(failed)?;
            let mut data = vec![0; len as usize];
            let count = file.read(&mut data).map_err(failed)?;
            if count == 0 {
                return Err(StatusCode::Eof);
            }
            data.truncate(count);
            Ok(Data { id, data })
        }

        async fn write(
            &mut self,
            id: u32,
            handle: SftpHandle,
            offset: u64,
            data: Vec<u8>,
        ) -> Result<Status, Self::Error> {
            let handle = key(&handle);
            let file = self.files.get_mut(&handle).ok_or(StatusCode::Failure)?;
            file.seek(SeekFrom::Start(offset)).map_err(failed)?;
            file.write_all(&data).map_err(failed)?;
            Ok(ok(id))
        }

        async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
            let handle = key(&handle);
            self.files.remove(&handle);
            self.listed.remove(&handle);
            Ok(ok(id))
        }

        async fn rename(
            &mut self,
            id: u32,
            from: String,
            to: String,
        ) -> Result<Status, Self::Error> {
            let target = self.local(&to);
            if fs::symlink_metadata(&target).is_ok() {
                return Err(StatusCode::Failure);
            }
            fs::rename(self.local(&from), target).map_err(failed)?;
            Ok(ok(id))
        }

        async fn remove(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
            fs::remove_file(self.local(&path)).map_err(failed)?;
            Ok(ok(id))
        }

        async fn mkdir(
            &mut self,
            id: u32,
            path: String,
            _: FileAttributes,
        ) -> Result<Status, Self::Error> {
            fs::create_dir(self.local(&path)).map_err(failed)?;
            Ok(ok(id))
        }

        async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
            fs::remove_dir(self.local(&path)).map_err(failed)?;
            Ok(ok(id))
        }

        async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
            let metadata = fs::metadata(self.local(&path)).map_err(|_| StatusCode::NoSuchFile)?;
            Ok(Attrs {
                id,
                attrs: attrs(&metadata),
            })
        }

        async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
            let metadata =
                fs::symlink_metadata(self.local(&path)).map_err(|_| StatusCode::NoSuchFile)?;
            Ok(Attrs {
                id,
                attrs: attrs(&metadata),
            })
        }

        async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
            let handle = key(&handle);
            let file = self.files.get(&handle).ok_or(StatusCode::Failure)?;
            let metadata = file.metadata().map_err(failed)?;
            Ok(Attrs {
                id,
                attrs: attrs(&metadata),
            })
        }
    }
}
