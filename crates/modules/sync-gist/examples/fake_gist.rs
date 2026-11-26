//! A local stand-in for GitHub's Gist API, and a second device, for real-key flows. No network.
//!
//! `fake_gist serve PORT` answers like the Gist API for one private Gist, `abc123`.
//! `fake_gist device API GIST PASSPHRASE STATE_DIR CONFIG` syncs `CONFIG` as another device,
//! keeping its own side of every conflict, and prints the outcome.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use dt_config::Config;
use dt_mod_sync_gist::gist::{FILE_NAME, GistBackend};
use dt_mod_sync_gist::{KdfCost, Resolution, SECTIONS, SyncCrypto, SyncEngine};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

fn read(stream: &mut TcpStream) -> (String, String) {
    let mut request = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let read = stream.read(&mut chunk).unwrap_or(0);
        request.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&request).into_owned();
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text
                .to_lowercase()
                .lines()
                .find_map(|line| line.strip_prefix("content-length: ").map(str::to_owned))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if request.len() >= end + 4 + length || read == 0 {
                let line = text.lines().next().unwrap_or_default().to_owned();
                return (line, text[end + 4..].to_owned());
            }
        } else if read == 0 {
            return (String::new(), String::new());
        }
    }
}

fn answer(content: Option<&String>, version: u32) -> Value {
    let mut files = json!({});
    if let Some(content) = content {
        files[FILE_NAME] = json!({ "content": content });
    }
    json!({"id": "abc123", "files": files, "history": [{"version": format!("v{version}")}]})
}

fn serve(port: &str) {
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    let (mut content, mut version) = (None::<String>, 0);
    for mut stream in listener.incoming().flatten() {
        let (line, body) = read(&mut stream);
        let reply = if line.starts_with("POST /gists ") || line.starts_with("PATCH /gists/abc123 ")
        {
            let body: Value = serde_json::from_str(&body).unwrap_or_default();
            content = body["files"][FILE_NAME]["content"]
                .as_str()
                .map(str::to_owned);
            version += 1;
            answer(content.as_ref(), version)
        } else if line.starts_with("GET /gists/abc123 ") {
            answer(content.as_ref(), version)
        } else {
            json!({"message": "Not Found"})
        };
        let text = reply.to_string();
        let _ = stream.write_all(
            format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            )
            .as_bytes(),
        );
    }
}

fn device(args: &[String]) {
    let [api, gist, passphrase, dir, config] = args else {
        panic!("device API GIST PASSPHRASE STATE_DIR CONFIG");
    };
    std::fs::create_dir_all(dir).unwrap();
    let mut config: Config = toml::from_str(&std::fs::read_to_string(config).unwrap()).unwrap();
    let mut engine = SyncEngine::new(
        GistBackend::new(api, "ghp_device", gist),
        SyncCrypto::new(passphrase, KdfCost::DEFAULT),
        dir.into(),
        "other device",
        BTreeSet::new(),
    );
    let keep_mine: BTreeMap<String, Resolution> = SECTIONS
        .iter()
        .map(|name| ((*name).to_owned(), Resolution::KeepLocal))
        .collect();
    let outcome = engine.sync(&mut config, &keep_mine).unwrap();
    engine.commit().unwrap();
    println!("{outcome:?}");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("serve") if args.len() == 2 => serve(&args[1]),
        Some("device") => device(&args[1..]),
        _ => {
            panic!("usage: fake_gist serve PORT | fake_gist device API GIST PASSPHRASE DIR CONFIG")
        }
    }
}
