//! SFTP client against an in-process server.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl,
    clippy::too_many_lines
)]

use dt_mod_sftp::{SftpClient, SftpError, SudoNeeds, Transfer, sudo_check};
use dt_mod_ssh::{KnownHosts, SshAuth, SshConfig, SshError, SshSession, SshTarget};
use russh::keys::PrivateKey;
use russh::keys::ssh_key::{Algorithm, HashAlg};
use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, Status, StatusCode,
    Version,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;
type Dirs = Arc<Mutex<BTreeSet<String>>>;

/// How the simulated server's `sudo` behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SudoMode {
    Password,
    Free,
    Missing,
}

/// Modification time of every test entry.
const MTIME: u32 = 1_700_000_000;

#[derive(Clone)]
struct Server {
    files: Files,
    dirs: Dirs,
    sudo: Arc<Mutex<SudoMode>>,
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

    /// Simulates a server with `sudo` and `sftp-server`, as the elevation commands expect.
    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(command).into_owned();
        let Some(channel) = self.channels.lock().unwrap().remove(&id) else {
            return Ok(());
        };
        session.channel_success(id)?;
        let mode = *self.sudo.lock().unwrap();
        let (files, dirs) = (self.files.clone(), self.dirs.clone());
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut stream = channel.into_stream();
            if command.starts_with("command -v sudo") {
                let reply = match mode {
                    SudoMode::Missing => "DUSKTERM_NO_SUDO\n",
                    SudoMode::Free => {
                        "DUSKTERM_SFTP=/usr/lib/openssh/sftp-server\nDUSKTERM_SUDO_FREE\n"
                    }
                    SudoMode::Password => {
                        "DUSKTERM_SFTP=/usr/lib/openssh/sftp-server\nDUSKTERM_SUDO_PASSWORD\n"
                    }
                };
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.shutdown().await;
                return;
            }
            if !command.starts_with("sudo -S") || !command.contains("/usr/lib/openssh/sftp-server")
            {
                return;
            }
            if mode == SudoMode::Password {
                let mut line = Vec::new();
                let mut byte = [0u8; 1];
                while stream.read_exact(&mut byte).await.is_ok() && byte[0] != b'\n' {
                    line.push(byte[0]);
                }
                if line != b"rootpw" {
                    // sudo prints its complaint on standard error and gives up.
                    let _ = stream.shutdown().await;
                    return;
                }
            }
            let _ = stream.write_all(b"DUSKTERM_SUDO_OK\n").await;
            russh_sftp::server::run(
                stream,
                Sftp {
                    files,
                    dirs,
                    listed: false,
                },
            )
            .await;
        });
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
                dirs: self.dirs.clone(),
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
    dirs: Dirs,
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

fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) => "/",
        Some(index) => &path[..index],
        None => "",
    }
}

fn attributes(size: u64) -> FileAttributes {
    FileAttributes {
        size: Some(size),
        permissions: Some(0o100_644),
        mtime: Some(MTIME),
        ..FileAttributes::default()
    }
}

fn directory() -> FileAttributes {
    FileAttributes {
        size: Some(4096),
        permissions: Some(0o040_755),
        mtime: Some(MTIME),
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
        if !self.dirs.lock().unwrap().contains(&path) {
            return Err(StatusCode::NoSuchFile);
        }
        self.listed = false;
        Ok(Handle {
            id,
            handle: path.into(),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        if self.listed {
            return Err(StatusCode::Eof);
        }
        self.listed = true;
        let dir = path_of(&handle);
        let name = |path: &str| path.rsplit('/').next().unwrap().to_owned();
        let mut files: Vec<File> = self
            .files
            .lock()
            .unwrap()
            .iter()
            .filter(|(path, _)| parent(path) == dir)
            .map(|(path, data)| File::new(name(path), attributes(data.len() as u64)))
            .collect();
        files.extend(
            self.dirs
                .lock()
                .unwrap()
                .iter()
                .filter(|path| path.as_str() != "/" && parent(path) == dir)
                .map(|path| File::new(name(path), directory())),
        );
        if dir == "/files" {
            files.push(File::new("../evil", attributes(1)));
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
        let mut files = self.files.lock().unwrap();
        if flags.contains(OpenFlags::CREATE) {
            if !self.dirs.lock().unwrap().contains(parent(&path)) {
                return Err(StatusCode::NoSuchFile);
            }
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
        if files.contains_key(&to) || self.dirs.lock().unwrap().contains(&to) {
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

    async fn mkdir(
        &mut self,
        id: u32,
        path: String,
        _: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let mut dirs = self.dirs.lock().unwrap();
        if dirs.contains(&path)
            || self.files.lock().unwrap().contains_key(&path)
            || !dirs.contains(parent(&path))
        {
            return Err(StatusCode::Failure);
        }
        dirs.insert(path);
        Ok(ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        let mut dirs = self.dirs.lock().unwrap();
        let busy = dirs.iter().any(|dir| dir != &path && parent(dir) == path)
            || self
                .files
                .lock()
                .unwrap()
                .keys()
                .any(|file| parent(file) == path);
        if busy || !dirs.remove(&path) {
            return Err(StatusCode::Failure);
        }
        Ok(ok(id))
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, Self::Error> {
        Ok(ok(id))
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        if self.dirs.lock().unwrap().contains(&path) {
            return Ok(Attrs {
                id,
                attrs: directory(),
            });
        }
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
    dirs: Dirs,
    sudo: Arc<Mutex<SudoMode>>,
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
    let dirs: Dirs = Arc::new(Mutex::new(BTreeSet::from([
        "/".to_owned(),
        "/files".to_owned(),
    ])));
    let shared_dirs = dirs.clone();
    let sudo = Arc::new(Mutex::new(SudoMode::Password));
    let shared_sudo = sudo.clone();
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
                    dirs: shared_dirs.clone(),
                    sudo: shared_sudo.clone(),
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
        dirs,
        sudo,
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
        forwards: Vec::new(),
        agent_forward: None,
        x11: None,
        prompter: None,
        command: None,
        jump: None,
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

#[test]
fn entries_carry_time_and_mode() {
    let server = server();
    server.dirs.lock().unwrap().insert("/files/sub".to_owned());
    let entries = client(&server).list("/files").unwrap();
    let file = entries
        .iter()
        .find(|entry| entry.name == "hello.txt")
        .unwrap();
    assert_eq!(file.modified, Some(u64::from(MTIME)));
    assert_eq!(file.mode, Some(0o100_644));
    assert!(!file.is_dir && !file.is_symlink);
    let dir = entries.iter().find(|entry| entry.name == "sub").unwrap();
    assert!(dir.is_dir);
}

#[test]
fn creates_and_deletes_directories_recursively() {
    let server = server();
    let client = client(&server);
    client.create_dir("/files/new").unwrap();
    client.create_dir("/files/new/inner").unwrap();
    let local = temp_dir().join("note.txt");
    fs::write(&local, b"x").unwrap();
    client.upload(&local, "/files/new/inner").unwrap();
    assert!(client.is_dir("/files/new").unwrap());
    client.remove("/files/new").unwrap();
    assert!(!server.dirs.lock().unwrap().contains("/files/new"));
    assert!(
        !server
            .files
            .lock()
            .unwrap()
            .contains_key("/files/new/inner/note.txt")
    );
    client.remove("/files/hello.txt").unwrap();
    assert!(server.files.lock().unwrap().is_empty());
}

#[test]
fn downloads_a_directory_tree_with_progress() {
    let server = server();
    {
        let mut dirs = server.dirs.lock().unwrap();
        dirs.insert("/files/tree".to_owned());
        dirs.insert("/files/tree/sub".to_owned());
        let mut files = server.files.lock().unwrap();
        files.insert("/files/tree/a.txt".to_owned(), b"aaa".to_vec());
        files.insert("/files/tree/sub/b.txt".to_owned(), b"bbbbb".to_vec());
    }
    let dir = temp_dir();
    let transfer = Transfer::default();
    let saved = client(&server)
        .download_dir("/files/tree", &dir, &transfer)
        .unwrap();
    assert_eq!(saved, dir.join("tree"));
    assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"aaa");
    assert_eq!(fs::read(dir.join("tree/sub/b.txt")).unwrap(), b"bbbbb");
    assert_eq!(transfer.progress(), (8, 8));
    // An existing local directory is never merged into.
    let again = client(&server).download_dir("/files/tree", &dir, &Transfer::default());
    assert!(matches!(again, Err(SftpError::Exists(_))));
}

#[test]
fn uploads_a_directory_tree() {
    let server = server();
    let root = temp_dir().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("README"), b"readme").unwrap();
    fs::write(root.join("src/main.rs"), b"fn main() {}").unwrap();
    let transfer = Transfer::default();
    client(&server)
        .upload_dir(&root, "/files", &transfer)
        .unwrap();
    let files = server.files.lock().unwrap();
    assert_eq!(files.get("/files/project/README").unwrap(), b"readme");
    assert_eq!(
        files.get("/files/project/src/main.rs").unwrap(),
        b"fn main() {}"
    );
    assert_eq!(transfer.progress(), (18, 18));
}

#[test]
fn a_cancelled_download_leaves_nothing() {
    let server = server();
    let dir = temp_dir();
    let transfer = Transfer::default();
    transfer.cancel();
    let result = client(&server).download_with("/files/hello.txt", &dir, &transfer);
    assert!(matches!(result, Err(SftpError::Cancelled)));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn downloads_under_a_chosen_name_without_replacing() {
    let server = server();
    let dir = temp_dir();
    let target = dir.join("renamed.txt");
    let transfer = Transfer::default();
    client(&server)
        .download_as("/files/hello.txt", &target, &transfer)
        .unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"hello sftp");
    assert_eq!(transfer.progress(), (10, 10));
    let again = client(&server).download_as("/files/hello.txt", &target, &Transfer::default());
    assert!(matches!(again, Err(SftpError::Exists(_))));
}

fn shell(server: &TestServer) -> SshSession {
    let mut known = KnownHosts::in_memory();
    known
        .trust("127.0.0.1", server.port, &server.fingerprint)
        .unwrap();
    SshSession::connect(config(server.port), &known, Quiet).unwrap()
}

#[test]
fn sudo_check_reports_what_the_server_needs() {
    let server = server();
    let session = shell(&server);
    assert_eq!(sudo_check(&session).unwrap(), SudoNeeds::Password);
    *server.sudo.lock().unwrap() = SudoMode::Free;
    assert_eq!(sudo_check(&session).unwrap(), SudoNeeds::Nothing);
    *server.sudo.lock().unwrap() = SudoMode::Missing;
    assert!(matches!(sudo_check(&session), Err(SftpError::NoSudo)));
}

#[test]
fn sudo_sftp_runs_with_the_right_password() {
    let server = server();
    let session = shell(&server);
    let client = SftpClient::over_sudo(&session, Some("rootpw")).unwrap();
    let names: Vec<String> = client
        .list("/files")
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert!(names.contains(&"hello.txt".to_owned()), "{names:?}");
}

#[test]
fn sudo_sftp_refuses_a_wrong_password() {
    let server = server();
    let session = shell(&server);
    assert!(matches!(
        SftpClient::over_sudo(&session, Some("nope")),
        Err(SftpError::SudoRefused)
    ));
}

#[test]
fn sudo_sftp_without_password_when_not_needed() {
    let server = server();
    *server.sudo.lock().unwrap() = SudoMode::Free;
    let session = shell(&server);
    let client = SftpClient::over_sudo(&session, None).unwrap();
    assert_ne!(client.list("/files").unwrap().len(), 0);
}

/// Saving an edited file replaces the remote one, as Tabby's publish step: through a temporary
/// name and a backup, never leaving a half-written file.
#[test]
fn replace_writes_through_a_temporary_name() {
    let server = server();
    let local = temp_dir().join("hello.txt");
    fs::write(&local, b"edited").unwrap();
    let transfer = Transfer::default();
    client(&server)
        .replace(&local, "/files/hello.txt", &transfer)
        .unwrap();
    let files = server.files.lock().unwrap();
    assert_eq!(files.get("/files/hello.txt").unwrap(), b"edited");
    assert_eq!(
        files.len(),
        1,
        "temporary or backup file left: {:?}",
        files.keys()
    );
    assert_eq!(transfer.progress(), (6, 6));
}

#[test]
fn replace_creates_a_missing_file() {
    let server = server();
    let local = temp_dir().join("fresh.txt");
    fs::write(&local, b"new").unwrap();
    client(&server)
        .replace(&local, "/files/fresh.txt", &Transfer::default())
        .unwrap();
    assert_eq!(
        server
            .files
            .lock()
            .unwrap()
            .get("/files/fresh.txt")
            .unwrap(),
        b"new"
    );
}
