//! The update check: at most daily, off without a URL, and against a local signed feed.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_updater::{
    CheckResult, Settings, TARGET, UpdateError, Version, check, due, pick, settings_from,
    verify_manifest,
};
use ed25519_dalek::{Signer, SigningKey};
use std::io::{Read, Write};
use std::net::TcpListener;

#[test]
fn checks_at_most_daily() {
    let t = 1_700_000_000;
    assert!(due(None, t));
    assert!(!due(Some(t), t));
    assert!(!due(Some(t), t + 86_399));
    assert!(due(Some(t), t + 86_400));
    // A last check in the future (the clock went back) does not stop checks for days.
    assert!(due(Some(t + 10), t));
}

#[test]
fn empty_url_is_disabled() {
    // Nothing listens anywhere: any HTTP call would fail with an error, not `Disabled`.
    let key = SigningKey::from_bytes(&[3; 32]).verifying_key();
    for url in ["", "   "] {
        let checked = check(url, Version::new(0, 0, 0), &[key], false).unwrap();
        assert_eq!(checked.result, CheckResult::Disabled, "{url:?}");
        assert!(checked.artifact.is_none());
    }
}

#[test]
fn settings_have_their_defaults() {
    assert_eq!(
        settings_from(None),
        Settings {
            channel: None,
            url: String::new(),
            check_on_start: true,
            last_check: None,
        }
    );
    let table: toml::Table = toml::from_str(
        "url = \" https://example.invalid/latest.json \"\ncheck_on_start = false\nlast_check = 42\n",
    )
    .unwrap();
    assert_eq!(
        settings_from(Some(&table)),
        Settings {
            channel: None,
            url: "https://example.invalid/latest.json".to_owned(),
            check_on_start: false,
            last_check: Some(42),
        }
    );
}

/// Serves `files` (path, body) to as many GETs as there are files, then stops.
fn serve(files: Vec<(String, Vec<u8>)>) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        for _ in 0..files.len() {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            while !String::from_utf8_lossy(&request).contains("\r\n\r\n") {
                let read = stream.read(&mut chunk).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
            }
            let request = String::from_utf8_lossy(&request).into_owned();
            let path = request.split_whitespace().nth(1).unwrap_or_default();
            let answer = files.iter().find(|(name, _)| name == path);
            let head = answer.map_or_else(
                || {
                    "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                        .to_owned()
                },
                |(_, body)| {
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    )
                },
            );
            let _ = stream.write_all(head.as_bytes());
            if let Some((_, body)) = answer {
                let _ = stream.write_all(body);
            }
        }
    });
    (base, handle)
}

fn feed(version: &str) -> Vec<u8> {
    format!(
        "{{\"version\":\"{version}\",\"targets\":{{\"{TARGET}\":{{\"url\":\"https://example.invalid/duskterm\",\"sha256\":\"{}\",\"size\":10}}}}}}",
        "a".repeat(64)
    )
    .into_bytes()
}

#[test]
fn newer_signed_version_is_available() {
    let key = SigningKey::from_bytes(&[5; 32]);
    let bytes = feed("0.3.0");
    let signature = key.sign(&bytes).to_bytes().to_vec();
    let (base, server) = serve(vec![
        ("/latest.json".to_owned(), bytes),
        ("/latest.json.sig".to_owned(), signature),
    ]);
    let checked = check(
        &format!("{base}/latest.json"),
        Version::new(0, 2, 9),
        &[key.verifying_key()],
        false,
    )
    .unwrap();
    server.join().unwrap();
    if TARGET == "unsupported" {
        assert_eq!(checked.result, CheckResult::UpToDate);
        return;
    }
    assert_eq!(
        checked.result,
        CheckResult::Available(Version::new(0, 3, 0))
    );
    assert_eq!(checked.artifact.unwrap().size, 10);
}

/// A build with no in-app updates (macOS) has the `"unsupported"` target: a feed entry under
/// that name is never offered, on any platform.
#[test]
fn unsupported_target_never_matches() {
    let key = SigningKey::from_bytes(&[5; 32]);
    let bytes = format!(
        "{{\"version\":\"9.0.0\",\"targets\":{{\"unsupported\":{{\"url\":\"https://example.invalid/duskterm\",\"sha256\":\"{}\",\"size\":10}}}}}}",
        "a".repeat(64)
    )
    .into_bytes();
    let signature = key.sign(&bytes).to_bytes();
    let manifest = verify_manifest(&bytes, &signature, &key.verifying_key()).unwrap();
    assert!(pick(&manifest, "unsupported", Version::new(0, 0, 1)).is_none());
}

#[test]
fn same_version_is_up_to_date() {
    let key = SigningKey::from_bytes(&[5; 32]);
    let bytes = feed("0.3.0");
    let signature = key.sign(&bytes).to_bytes().to_vec();
    let (base, server) = serve(vec![
        ("/latest.json".to_owned(), bytes),
        ("/latest.json.sig".to_owned(), signature),
    ]);
    let checked = check(
        &format!("{base}/latest.json"),
        Version::new(0, 3, 0),
        &[key.verifying_key()],
        false,
    )
    .unwrap();
    server.join().unwrap();
    assert_eq!(checked.result, CheckResult::UpToDate);
    assert!(checked.artifact.is_none());
}

#[test]
fn feed_signed_by_another_key_is_refused() {
    let signer = SigningKey::from_bytes(&[5; 32]);
    let trusted = SigningKey::from_bytes(&[6; 32]).verifying_key();
    let bytes = feed("9.0.0");
    let signature = signer.sign(&bytes).to_bytes().to_vec();
    let (base, server) = serve(vec![
        ("/latest.json".to_owned(), bytes),
        ("/latest.json.sig".to_owned(), signature),
    ]);
    let result = check(
        &format!("{base}/latest.json"),
        Version::new(0, 0, 1),
        &[trusted],
        false,
    );
    server.join().unwrap();
    assert!(matches!(result, Err(UpdateError::Signature)), "{result:?}");
}

#[test]
fn short_signature_is_refused() {
    let key = SigningKey::from_bytes(&[5; 32]);
    let bytes = feed("9.0.0");
    let (base, server) = serve(vec![
        ("/latest.json".to_owned(), bytes),
        ("/latest.json.sig".to_owned(), vec![0; 63]),
    ]);
    let result = check(
        &format!("{base}/latest.json"),
        Version::new(0, 0, 1),
        &[key.verifying_key()],
        false,
    );
    server.join().unwrap();
    assert!(matches!(result, Err(UpdateError::Signature)), "{result:?}");
}

/// A feed naming a file outside the install directory fails the check itself, so nothing is
/// ever downloaded: the server only answers the manifest and its signature.
#[test]
fn traversal_name_fails_the_check_before_any_download() {
    let key = SigningKey::from_bytes(&[5; 32]);
    let bytes = format!(
        "{{\"version\":\"9.0.0\",\"targets\":{{\"{TARGET}\":{{\"url\":\"https://example.invalid/duskterm\",\"sha256\":\"{sha}\",\"size\":10,\"files\":[{{\"name\":\"../evil.dll\",\"url\":\"https://example.invalid/evil.dll\",\"sha256\":\"{sha}\",\"size\":10}}]}}}}}}",
        sha = "a".repeat(64)
    )
    .into_bytes();
    let signature = key.sign(&bytes).to_bytes().to_vec();
    let (base, server) = serve(vec![
        ("/latest.json".to_owned(), bytes),
        ("/latest.json.sig".to_owned(), signature),
    ]);
    let result = check(
        &format!("{base}/latest.json"),
        Version::new(0, 0, 1),
        &[key.verifying_key()],
        false,
    );
    server.join().unwrap();
    assert!(
        matches!(result, Err(UpdateError::Manifest(_))),
        "{result:?}"
    );
}

/// A channel with no release yet answers 404: that is no update, not an error.
#[test]
fn missing_feed_is_up_to_date() {
    let (base, server) = serve(vec![("/unused".to_owned(), Vec::new())]);
    let key = SigningKey::from_bytes(&[3; 32]).verifying_key();
    let checked = check(
        &format!("{base}/latest.json"),
        Version::new(0, 1, 0),
        &[key],
        false,
    )
    .unwrap();
    assert_eq!(checked.result, CheckResult::UpToDate);
    assert!(checked.artifact.is_none());
    server.join().unwrap();
}

/// A stable-channel build never takes a pre-release, whatever the feed says.
#[test]
fn stable_channel_refuses_a_prerelease_feed() {
    let key = SigningKey::from_bytes(&[5; 32]);
    let body = feed("0.2.0-rc1");
    let sig = key.sign(&body).to_bytes().to_vec();
    let files = vec![
        ("/latest.json".to_owned(), body.clone()),
        ("/latest.json.sig".to_owned(), sig.clone()),
    ];
    let (base, server) = serve(files.clone());
    let stable = check(
        &format!("{base}/latest.json"),
        Version::new(0, 1, 0),
        &[key.verifying_key()],
        false,
    )
    .unwrap();
    assert_eq!(stable.result, CheckResult::UpToDate);
    server.join().unwrap();
    let (base, server) = serve(files);
    let canary = check(
        &format!("{base}/latest.json"),
        Version::new(0, 1, 0),
        &[key.verifying_key()],
        true,
    )
    .unwrap();
    server.join().unwrap();
    // A build with no in-app updates (macOS) is never offered one, on either channel.
    if TARGET == "unsupported" {
        assert_eq!(canary.result, CheckResult::UpToDate);
    } else {
        assert!(matches!(canary.result, CheckResult::Available(_)));
    }
}
