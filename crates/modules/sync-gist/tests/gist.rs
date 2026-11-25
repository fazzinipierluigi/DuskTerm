//! The Gist transport against a local server that answers like GitHub's Gist API. No network.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_config::Config;
use dt_mod_sync_gist::gist::{FILE_NAME, GistBackend};
use dt_mod_sync_gist::{
    BackendError, KdfCost, Resolution, SyncBackend, SyncCrypto, SyncEngine, SyncOutcome,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

const CHEAP: KdfCost = KdfCost {
    memory_kib: 256,
    iterations: 1,
    parallelism: 1,
};

#[derive(Default)]
struct Gist {
    content: Option<String>,
    version: u32,
    /// Authorization headers seen, to check the token travels only there.
    tokens: Vec<String>,
}

fn read(stream: &mut TcpStream) -> (String, String, String) {
    let mut request = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let read = stream.read(&mut chunk).unwrap();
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
                let head = text[..end].to_owned();
                let line = head.lines().next().unwrap_or_default().to_owned();
                let auth = head
                    .lines()
                    .find(|l| l.to_lowercase().starts_with("authorization:"))
                    .unwrap_or_default()
                    .to_owned();
                return (line, auth, text[end + 4..].to_owned());
            }
        }
    }
}

fn answer(gist: &Gist) -> Value {
    let mut files = json!({});
    if let Some(content) = &gist.content {
        files[FILE_NAME] = json!({ "content": content });
    }
    json!({"id": "abc123", "files": files, "history": [{"version": format!("v{}", gist.version)}]})
}

/// Serves Gist requests until the test ends.
fn github(state: Arc<Mutex<Gist>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let (line, auth, body) = read(&mut stream);
            let mut gist = state.lock().unwrap();
            gist.tokens.push(auth);
            let reply =
                if line.starts_with("POST /gists ") || line.starts_with("PATCH /gists/abc123 ") {
                    let body: Value = serde_json::from_str(&body).unwrap();
                    if line.starts_with("POST") {
                        assert_eq!(body["public"], false, "the Gist must be private");
                    }
                    gist.content = body["files"][FILE_NAME]["content"]
                        .as_str()
                        .map(str::to_owned);
                    gist.version += 1;
                    answer(&gist)
                } else if line.starts_with("GET /gists/abc123 ") {
                    answer(&gist)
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
    });
    api
}

fn engine(api: &str, gist: &str) -> SyncEngine<GistBackend> {
    let dir =
        std::env::temp_dir().join(format!("dt-gist-{}-{}", std::process::id(), rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    SyncEngine::new(
        GistBackend::new(api, "ghp_test", gist),
        SyncCrypto::new("pass phrase", CHEAP),
        dir,
        "device",
        BTreeSet::new(),
    )
}

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

#[test]
fn two_devices_sync_through_a_private_gist() {
    let state = Arc::new(Mutex::new(Gist::default()));
    let api = github(state.clone());

    // The first device creates the Gist.
    let mut first = engine(&api, "");
    let mut config = Config::default();
    config.terminal.font_size = 17.0;
    assert_eq!(
        first.sync(&mut config, &BTreeMap::new()).unwrap(),
        SyncOutcome::Pushed
    );
    first.commit().unwrap();
    let stored = state.lock().unwrap().content.clone().unwrap();
    assert!(
        !stored.contains("font_size"),
        "the payload must be encrypted"
    );

    // The second device reads it with the Gist id and the passphrase.
    let mut second = engine(&api, "abc123");
    let mut other = Config::default();
    // Both sides have their own settings and no common base: the user picks a side.
    let outcome = second.sync(&mut other, &BTreeMap::new()).unwrap();
    assert!(matches!(outcome, SyncOutcome::Conflicts(_)), "{outcome:?}");
    let keep_remote: BTreeMap<String, Resolution> = dt_mod_sync_gist::SECTIONS
        .iter()
        .map(|name| ((*name).to_owned(), Resolution::KeepRemote))
        .collect();
    let outcome = second.sync(&mut other, &keep_remote).unwrap();
    assert!(matches!(outcome, SyncOutcome::Pulled { .. }), "{outcome:?}");
    assert!((other.terminal.font_size - 17.0).abs() < f32::EPSILON);
    assert!(
        state
            .lock()
            .unwrap()
            .tokens
            .iter()
            .all(|auth| auth == "authorization: Bearer ghp_test")
    );
}

#[test]
fn a_stale_revision_is_refused() {
    let state = Arc::new(Mutex::new(Gist {
        content: Some("AAAA".to_owned()),
        version: 5,
        tokens: Vec::new(),
    }));
    let api = github(state);
    let mut backend = GistBackend::new(&api, "ghp_test", "abc123");
    assert_eq!(backend.fetch().unwrap().unwrap().revision, "v5");
    assert_eq!(
        backend.push(b"new", Some("v4")),
        Err(BackendError::RevisionChanged)
    );
    assert_eq!(backend.push(b"new", Some("v5")).unwrap(), "v6");
}
