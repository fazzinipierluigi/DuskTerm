//! SFTP client against an in-process server.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl,
    clippy::too_many_lines
)]

use dt_mod_sftp::{SftpClient, SftpError};
use dt_mod_ssh::{KnownHosts, SshAuth, SshConfig, SshError, SshSession, SshTarget};
use russh::keys::PrivateKey;
use russh::keys::ssh_key::{Algorithm, HashAlg};
use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, Status, StatusCode,
    Version,
};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

#[derive(Clone)]
struct Server {
    files: Files,
    channels: Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
    logins: Arc<AtomicUsize>,
}

impl russh::server::Handler for Server {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, Self::Error> {
        self.logins.fetch_add(1, Ordering::Relaxed);
        Ok(if password == "pw" {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.lock().unwrap().insert(channel.id(), channel);
        reply.accept().await;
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
        _: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        session.data(channel, b"$ ".to_vec())?;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let channel = self.channels.lock().unwrap().remove(&id);
        if let (Some(channel), "sftp") = (channel, name) {
            session.channel_success(id)?;
            let handler = Sftp {
                files: self.files.clone(),
                listed: false,
            };
            russh_sftp::server::run(channel.into_stream(), handler).await;
        } else {
            session.channel_failure(id)?;
        }
        Ok(())
    }
}

struct Sftp {
    files: Files,
    listed: bool,
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".to_owned(),
        language_tag: "en".to_owned(),
    }
}

fn path_of(handle: &SftpHandle) -> String {
    String::from_utf8_lossy(handle.as_ref()).into_owned()
}

fn attributes(size: u64) -> FileAttributes {
    FileAttributes {
        size: Some(size),
        permissions: Some(0o100_644),
        ..FileAttributes::default()
    }
}

impl russh_sftp::server::Handler for Sftp {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(&mut self, _: u32, _: HashMap<String, String>) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
        Ok(Name {
            id,
            files: vec![File::dummy(path)],
        })
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
        self.listed = false;
        Ok(Handle {
            id,
            handle: path.into(),
        })
    }

    async fn readdir(&mut self, id: u32, _: SftpHandle) -> Result<Name, Self::Error> {
        if self.listed {
            return Err(StatusCode::Eof);
        }
        self.listed = true;
        let mut files: Vec<File> = self
            .files
            .lock()
            .unwrap()
            .iter()
            .map(|(path, data)| {
                File::new(
                    path.rsplit('/').next().unwrap(),
                    attributes(data.len() as u64),
                )
            })
            .collect();
        files.push(File::new("../evil", attributes(1)));
        Ok(Name { id, files })
    }

    async fn open(
        &mut self,
        id: u32,
        path: String,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let mut files = self.files.lock().unwrap();
        if flags.contains(OpenFlags::CREATE) {
            files.insert(path.clone(), Vec::new());
        } else if !files.contains_key(&path) {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Handle {
            id,
            handle: path.into(),
        })
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let files = self.files.lock().unwrap();
        let data = files.get(&path_of(&handle)).ok_or(StatusCode::NoSuchFile)?;
        let start = usize::try_from(offset).unwrap();
        if start >= data.len() {
            return Err(StatusCode::Eof);
        }
        let end = data.len().min(start + len as usize);
        Ok(Data {
            id,
            data: data[start..end].to_vec(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        bytes: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let mut files = self.files.lock().unwrap();
        let data = files
            .get_mut(&path_of(&handle))
            .ok_or(StatusCode::NoSuchFile)?;
        let start = usize::try_from(offset).unwrap();
        if data.len() < start + bytes.len() {
            data.resize(start + bytes.len(), 0);
        }
        data[start..start + bytes.len()].copy_from_slice(&bytes);
        Ok(ok(id))
    }

    async fn rename(&mut self, id: u32, from: String, to: String) -> Result<Status, Self::Error> {
        let mut files = self.files.lock().unwrap();
        if files.contains_key(&to) {
            return Err(StatusCode::Failure);
        }
        let data = files.remove(&from).ok_or(StatusCode::NoSuchFile)?;
        files.insert(to, data);
        Ok(ok(id))
    }

    async fn remove(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        self.files
            .lock()
            .unwrap()
            .remove(&path)
            .ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, Self::Error> {
        Ok(ok(id))
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let files = self.files.lock().unwrap();
        let data = files.get(&path).ok_or(StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: attributes(data.len() as u64),
        })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        self.stat(id, path_of(&handle)).await
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        self.stat(id, path).await
    }
}

struct TestServer {
    port: u16,
    fingerprint: String,
    files: Files,
    logins: Arc<AtomicUsize>,
}

fn server() -> TestServer {
    let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let fingerprint = host_key
        .public_key()
        .fingerprint(HashAlg::Sha256)
        .to_string();
    let files: Files = Arc::new(Mutex::new(BTreeMap::from([(
        "/files/hello.txt".to_owned(),
        b"hello sftp".to_vec(),
    )])));
    let shared = files.clone();
    let logins = Arc::new(AtomicUsize::new(0));
    let counted = logins.clone();
    let (port_tx, port_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            port_tx.send(listener.local_addr().unwrap().port()).unwrap();
            let config = Arc::new(russh::server::Config {
                keys: vec![host_key],
                auth_rejection_time: Duration::from_millis(1),
                auth_rejection_time_initial: Some(Duration::ZERO),
                ..Default::default()
            });
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let handler = Server {
                    files: shared.clone(),
                    channels: Arc::default(),
                    logins: counted.clone(),
                };
                let config = config.clone();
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
        files,
        logins,
    }
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn temp_dir() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dt-sftp-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn config(port: u16) -> SshConfig {
    SshConfig {
        target: SshTarget {
            host: "127.0.0.1".to_owned(),
            port,
            user: "dusk".to_owned(),
        },
        auth: SshAuth::Password(Zeroizing::new("pw".to_owned())),
        cols: 80,
        rows: 24,
    }
}

fn client(server: &TestServer) -> SftpClient {
    let mut known = KnownHosts::in_memory();
    known
        .trust("127.0.0.1", server.port, &server.fingerprint)
        .unwrap();
    SftpClient::connect(&config(server.port), &known).unwrap()
}

#[test]
fn lists_and_hides_unsafe_names() {
    let server = server();
    let entries = client(&server).list("/files").unwrap();
    let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["hello.txt"]);
    assert_eq!(entries[0].size, 10);
    assert!(!entries[0].is_dir);
}

#[test]
fn downloads_a_file() {
    let server = server();
    let dir = temp_dir();
    let saved = client(&server).download("/files/hello.txt", &dir).unwrap();
    assert_eq!(saved, dir.join("hello.txt"));
    assert_eq!(fs::read(&saved).unwrap(), b"hello sftp");
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        1,
        "partial file left behind"
    );
}

#[test]
fn download_never_overwrites() {
    let server = server();
    let dir = temp_dir();
    fs::write(dir.join("hello.txt"), b"mine").unwrap();
    let result = client(&server).download("/files/hello.txt", &dir);
    assert!(matches!(result, Err(SftpError::Exists(_))));
    assert_eq!(fs::read(dir.join("hello.txt")).unwrap(), b"mine");
}

#[test]
fn download_rejects_unsafe_names() {
    let server = server();
    let dir = temp_dir();
    let result = client(&server).download("/files/..", &dir);
    assert!(matches!(result, Err(SftpError::UnsafeName)));
}

#[test]
fn failed_download_leaves_no_file() {
    let server = server();
    let dir = temp_dir();
    assert!(
        client(&server)
            .download("/files/missing.txt", &dir)
            .is_err()
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn uploads_a_file() {
    let server = server();
    let dir = temp_dir();
    let local = dir.join("up.bin");
    let body: Vec<u8> = (0..200_000u32)
        .map(|value| value.to_le_bytes()[0])
        .collect();
    fs::write(&local, &body).unwrap();
    client(&server).upload(&local, "/files").unwrap();
    assert_eq!(
        server.files.lock().unwrap().get("/files/up.bin").unwrap(),
        &body
    );
}

#[test]
fn unknown_host_key_is_refused() {
    let server = server();
    let result = SftpClient::connect(&config(server.port), &KnownHosts::in_memory());
    assert!(matches!(
        result,
        Err(SftpError::Ssh(SshError::UnknownHostKey { .. }))
    ));
}

#[cfg(unix)]
#[test]
fn download_does_not_replace_a_dangling_symlink() {
    let server = server();
    let dir = temp_dir();
    let outside = dir.join("outside-target");
    std::os::unix::fs::symlink(&outside, dir.join("hello.txt")).unwrap();
    let result = client(&server).download("/files/hello.txt", &dir);
    assert!(matches!(result, Err(SftpError::Exists(_))), "{result:?}");
    assert!(
        fs::symlink_metadata(dir.join("hello.txt"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(!outside.exists());
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        1,
        "partial file left behind"
    );
}

#[cfg(unix)]
#[test]
fn downloads_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let server = server();
    let dir = temp_dir();
    let saved = client(&server).download("/files/hello.txt", &dir).unwrap();
    assert_eq!(
        fs::metadata(saved).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn upload_never_replaces_a_remote_file() {
    let server = server();
    let dir = temp_dir();
    let local = dir.join("hello.txt");
    fs::write(&local, b"new content").unwrap();
    assert!(matches!(
        client(&server).upload(&local, "/files"),
        Err(SftpError::RemoteExists(_))
    ));
    let files = server.files.lock().unwrap();
    assert_eq!(files.get("/files/hello.txt").unwrap(), b"hello sftp");
    assert_eq!(files.len(), 1, "temporary upload left behind");
}

struct Quiet;

impl dt_pty::PtySink for Quiet {
    fn output(&self, _: &[u8]) {}
    fn exited(&self, _: Option<i32>) {}
}

/// As Tabby, the SFTP panel uses the tab's connection: no second login.
#[test]
fn sftp_opens_on_the_shell_connection() {
    let server = server();
    let mut known = KnownHosts::in_memory();
    known
        .trust("127.0.0.1", server.port, &server.fingerprint)
        .unwrap();
    let session = SshSession::connect(config(server.port), &known, Quiet).unwrap();
    let stream = session.open_subsystem("sftp").unwrap();
    let client = SftpClient::over(stream).unwrap();
    let names: Vec<String> = client
        .list("/files")
        .unwrap()
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert!(names.contains(&"hello.txt".to_owned()), "{names:?}");
    assert_eq!(server.logins.load(Ordering::Relaxed), 1);
    drop(session);
}
