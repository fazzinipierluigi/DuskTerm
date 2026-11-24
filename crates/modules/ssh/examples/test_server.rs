//! Local SSH server for UI tests. Accepts user `dusk`, password `pw`, and logs what it receives.
//! Usage: `test_server <port> <log file> [host key file]`. A key file keeps the host key across restarts.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl
)]

use russh::keys::PrivateKey;
use russh::keys::ssh_key::Algorithm;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId, Pty};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
struct Server(Arc<Mutex<std::fs::File>>, Vec<u8>);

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
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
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
        session.data(channel, b"ssh-ok$ ".to_vec())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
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
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let (config, handler) = (config.clone(), Server(state.clone(), Vec::new()));
        tokio::spawn(async move {
            if let Ok(session) = russh::server::run_stream(config, stream, handler).await {
                let _ = session.await;
            }
        });
    }
}
