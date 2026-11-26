//! Signed update manifest: signature first, then parsing, then version choice.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_updater::{
    DEV_PUBLIC_KEY, PUBLIC_KEY, RELEASE_PUBLIC_KEY, UpdateError, Version, pick, verify_manifest,
};
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use std::path::PathBuf;

/// A throwaway key for tests only, derived from a fixed public seed.
fn test_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn sign(key: &SigningKey, bytes: &[u8]) -> [u8; 64] {
    key.sign(bytes).to_bytes()
}

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(path).unwrap()
}

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

#[test]
fn good_signature_parses() {
    let key = test_key(7);
    let bytes = fixture("manifest.json");
    let manifest = verify_manifest(&bytes, &sign(&key, &bytes), &key.verifying_key()).unwrap();
    assert_eq!(manifest.version, version("1.2.0"));
    assert_eq!(manifest.targets.len(), 3);
    let linux = &manifest.targets["x86_64-unknown-linux-gnu"];
    assert_eq!(
        linux.url,
        "https://example.invalid/1.2.0/duskterm-x86_64-unknown-linux-gnu"
    );
    assert_eq!(linux.sha256.len(), 64);
    assert_eq!(linux.size, 31_457_280);
}

#[test]
fn tampered_manifest_is_refused() {
    let key = test_key(7);
    let bytes = fixture("manifest.json");
    let signature = sign(&key, &bytes);
    // A change that keeps valid JSON: still the signature error.
    let mut tampered = bytes.clone();
    let at = tampered.iter().position(|&byte| byte == b'2').unwrap();
    tampered[at] = b'9';
    assert!(matches!(
        verify_manifest(&tampered, &signature, &key.verifying_key()),
        Err(UpdateError::Signature)
    ));
    // A change that breaks the JSON: a parse first would report `Manifest`, not `Signature`.
    let mut broken = bytes;
    broken[0] = b'x';
    assert!(matches!(
        verify_manifest(&broken, &signature, &key.verifying_key()),
        Err(UpdateError::Signature)
    ));
}

#[test]
fn wrong_key_is_refused() {
    let bytes = fixture("manifest.json");
    let signature = sign(&test_key(7), &bytes);
    assert!(matches!(
        verify_manifest(&bytes, &signature, &test_key(8).verifying_key()),
        Err(UpdateError::Signature)
    ));
}

#[test]
fn signed_but_invalid_manifest_is_a_manifest_error() {
    let key = test_key(7);
    for bytes in [
        &br#"{"version":"v1.2.0","targets":{}}"#[..],
        br#"{"version":"1.2.0","targets":{}}"#,
        br#"{"version":"1.2.0","targets":{"x":{"url":"https://a.invalid/x","sha256":"ab","size":1}}}"#,
        br#"{"version":"1.2.0","targets":{"x":{"url":"ftp://a.invalid/x","sha256":"0000000000000000000000000000000000000000000000000000000000000000","size":1}}}"#,
        br#"{"version":"1.2.0","targets":{"x":{"url":"https://a.invalid/x","sha256":"0000000000000000000000000000000000000000000000000000000000000000","size":0}}}"#,
        br#"{"version":"1.2.0","targets":{"x":{"url":"http://localhost:80@evil.example/x","sha256":"0000000000000000000000000000000000000000000000000000000000000000","size":1}}}"#,
        br#"{"version":"1.2.0"}"#,
        br#"{"version":"01.2.0","targets":{"x":{"url":"https://a.invalid/x","sha256":"0000000000000000000000000000000000000000000000000000000000000000","size":1}}}"#,
    ] {
        let result = verify_manifest(bytes, &sign(&key, bytes), &key.verifying_key());
        assert!(
            matches!(result, Err(UpdateError::Manifest(_))),
            "{}: {result:?}",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn never_downgrades() {
    let key = test_key(7);
    let manifest_for = |text: &str| {
        let bytes = format!(
            r#"{{"version":"{text}","targets":{{"t":{{"url":"https://a.invalid/t","sha256":"{}","size":1}}}}}}"#,
            "a".repeat(64)
        )
        .into_bytes();
        verify_manifest(&bytes, &sign(&key, &bytes), &key.verifying_key()).unwrap()
    };
    let current = version("1.2.0");
    assert!(pick(&manifest_for("1.1.9"), "t", current).is_none());
    assert!(pick(&manifest_for("1.2.0"), "t", current).is_none());
    assert!(pick(&manifest_for("1.10.0"), "t", current).is_some());
    assert!(pick(&manifest_for("1.10.0"), "other", current).is_none());
}

#[test]
fn version_needs_three_parts() {
    for bad in [
        "v1.2.0", "1.2", "1.2.0.0", "", "1..0", "1.2.x", " 1.2.0", "1.2.-0", "1.2.+0",
    ] {
        assert!(bad.parse::<Version>().is_err(), "{bad:?}");
    }
    assert_eq!(version("0.0.0"), Version(0, 0, 0));
    assert_eq!(version("1.10.0"), Version(1, 10, 0));
    assert!(version("1.10.0") > version("1.9.99"));
    assert!(version("2.0.0") > version("1.99.99"));
    assert_eq!(version("4.5.6").to_string(), "4.5.6");
    // Leading zeros are refused, as in semver and the release tag check.
    for bad in ["01.2.0", "1.02.0", "1.2.00", "00.0.0"] {
        assert!(bad.parse::<Version>().is_err(), "{bad:?}");
    }
    assert_eq!(version("10.20.30"), Version(10, 20, 30));
}

/// `http://` is accepted only when the host itself is a loopback name, never through userinfo,
/// a look-alike host or a port that is not digits.
#[test]
fn http_url_needs_a_real_loopback_host() {
    let key = test_key(7);
    let manifest = |url: &str| {
        format!(
            r#"{{"version":"1.2.0","targets":{{"x":{{"url":"{url}","sha256":"{}","size":1}}}}}}"#,
            "0".repeat(64)
        )
        .into_bytes()
    };
    for bad in [
        "http://localhost:80@evil.example/x",
        "http://localhost@evil.example/x",
        "http://user@localhost/x",
        "http://127.0.0.1.evil.example/x",
        "http://localhost.evil.example/x",
        "http://localhost:/x",
        "http://localhost:80x/x",
        "http://localhost:80?x",
        "http://[::1]:80@evil.example/x",
        "http://127.0.0.1:8080\\\\@evil.example/x",
        "http://evil.example/x",
    ] {
        let bytes = manifest(bad);
        let result = verify_manifest(&bytes, &sign(&key, &bytes), &key.verifying_key());
        assert!(
            matches!(result, Err(UpdateError::Manifest(_))),
            "{bad}: {result:?}"
        );
    }
    for good in [
        "http://localhost/x",
        "http://localhost",
        "http://localhost:8080/x",
        "http://127.0.0.1:1/duskterm",
        "http://[::1]:443/x",
        "https://user@example.invalid/x",
    ] {
        let bytes = manifest(good);
        verify_manifest(&bytes, &sign(&key, &bytes), &key.verifying_key())
            .unwrap_or_else(|error| panic!("{good}: {error}"));
    }
}

#[test]
fn embedded_keys_are_valid_and_distinct() {
    assert_ne!(DEV_PUBLIC_KEY, RELEASE_PUBLIC_KEY);
    assert_ne!(DEV_PUBLIC_KEY, [0; 32]);
    VerifyingKey::from_bytes(&DEV_PUBLIC_KEY).unwrap();
    VerifyingKey::from_bytes(&RELEASE_PUBLIC_KEY).unwrap();
    assert!(PUBLIC_KEY == DEV_PUBLIC_KEY || PUBLIC_KEY == RELEASE_PUBLIC_KEY);
}

#[test]
fn target_names_a_known_triple() {
    assert!(
        [
            "x86_64-pc-windows-msvc",
            "x86_64-pc-windows-gnu",
            "x86_64-unknown-linux-gnu",
            "unsupported",
        ]
        .contains(&dt_mod_updater::TARGET)
    );
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    assert_eq!(dt_mod_updater::TARGET, "x86_64-unknown-linux-gnu");
}

/// The example in `docs/updater-manifest.md` is a valid manifest.
#[test]
fn documented_example_parses() {
    let doc = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/updater-manifest.md"),
    )
    .unwrap();
    let start = doc.find("```json\n").expect("a ```json block") + "```json\n".len();
    let end = start + doc[start..].find("```").unwrap();
    let example = &doc.as_bytes()[start..end];
    let key = test_key(9);
    let manifest = verify_manifest(example, &sign(&key, example), &key.verifying_key()).unwrap();
    assert!(manifest.targets.contains_key("x86_64-unknown-linux-gnu"));
    assert!(manifest.targets.contains_key("x86_64-pc-windows-msvc"));
    assert!(manifest.targets.contains_key("x86_64-pc-windows-gnu"));
}
