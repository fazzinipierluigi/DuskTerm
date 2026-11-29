//! Signed update manifest: signature first, then parsing, then version choice.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_updater::{
    CI_PUBLIC_KEY, DEV_PUBLIC_KEY, Pre, PreKind, RELEASE_PUBLIC_KEY, TRUSTED_KEYS, UpdateError,
    Version, pick, trusted_keys, verify_manifest, verify_with_any,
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
    assert_eq!(version("0.0.0"), Version::new(0, 0, 0));
    assert_eq!(version("1.10.0"), Version::new(1, 10, 0));
    assert!(version("1.10.0") > version("1.9.99"));
    assert!(version("2.0.0") > version("1.99.99"));
    assert_eq!(version("4.5.6").to_string(), "4.5.6");
    // Leading zeros are refused, as in semver and the release tag check.
    for bad in ["01.2.0", "1.02.0", "1.2.00", "00.0.0"] {
        assert!(bad.parse::<Version>().is_err(), "{bad:?}");
    }
    assert_eq!(version("10.20.30"), Version::new(10, 20, 30));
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
}

#[test]
fn trusted_keys_are_ci_and_recovery() {
    assert_eq!(TRUSTED_KEYS, [CI_PUBLIC_KEY, RELEASE_PUBLIC_KEY]);
    assert!(!TRUSTED_KEYS.contains(&DEV_PUBLIC_KEY));
    assert_ne!(CI_PUBLIC_KEY, RELEASE_PUBLIC_KEY);
    assert_eq!(trusted_keys().unwrap().len(), 2);
}

#[test]
fn either_trusted_key_verifies() {
    let (a, b) = (test_key(21), test_key(22));
    let bytes = fixture("manifest.json");
    let signature = sign(&a, &bytes);
    for keys in [
        [a.verifying_key(), b.verifying_key()],
        [b.verifying_key(), a.verifying_key()],
    ] {
        verify_with_any(&bytes, &signature, &keys).unwrap();
    }
}

#[test]
fn untrusted_key_is_refused() {
    let bytes = fixture("manifest.json");
    let signature = sign(&test_key(21), &bytes);
    let keys = [test_key(22).verifying_key(), test_key(23).verifying_key()];
    assert!(matches!(
        verify_with_any(&bytes, &signature, &keys),
        Err(UpdateError::Signature)
    ));
    assert!(matches!(
        verify_with_any(&bytes, &signature, &[]),
        Err(UpdateError::Signature)
    ));
}

#[test]
fn target_names_a_known_triple() {
    assert!(
        [
            "x86_64-pc-windows-msvc",
            "x86_64-pc-windows-gnu",
            "x86_64-unknown-linux-gnu",
            "aarch64-pc-windows-msvc",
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
    // A Windows checkout may turn the doc's line ends into CRLF.
    let doc = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/updater-manifest.md"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    let start = doc.find("```json\n").expect("a ```json block") + "```json\n".len();
    let end = start + doc[start..].find("```").unwrap();
    let example = &doc.as_bytes()[start..end];
    let key = test_key(9);
    let manifest = verify_manifest(example, &sign(&key, example), &key.verifying_key()).unwrap();
    assert!(manifest.targets.contains_key("x86_64-unknown-linux-gnu"));
    assert!(manifest.targets.contains_key("x86_64-pc-windows-msvc"));
    assert!(manifest.targets.contains_key("x86_64-pc-windows-gnu"));
    let windows = &manifest.targets["x86_64-pc-windows-msvc"];
    let names: Vec<&str> = windows
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"]
    );
    let linux = &manifest.targets["x86_64-unknown-linux-gnu"].files;
    assert!(linux.is_empty(), "{linux:?}");
}

#[test]
fn manifest_without_extra_files_has_none() {
    let key = test_key(7);
    let bytes = fixture("manifest.json");
    let manifest = verify_manifest(&bytes, &sign(&key, &bytes), &key.verifying_key()).unwrap();
    assert!(
        manifest
            .targets
            .values()
            .all(|target| target.files.is_empty())
    );
}

#[test]
fn extra_files_round_trip() {
    let key = test_key(7);
    let bytes = fixture("manifest-files.json");
    let manifest = verify_manifest(&bytes, &sign(&key, &bytes), &key.verifying_key()).unwrap();
    let linux = &manifest.targets["x86_64-unknown-linux-gnu"].files;
    assert!(linux.is_empty(), "{linux:?}");
    let windows = &manifest.targets["x86_64-pc-windows-msvc"];
    let names: Vec<&str> = windows
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"]
    );
    let conpty = &windows.files[0];
    assert_eq!(
        conpty.url,
        "https://example.invalid/1.3.0/x86_64-pc-windows-msvc/conpty.dll"
    );
    assert_eq!(conpty.sha256, "2".repeat(64));
    assert_eq!(conpty.size, 100_352);
    // `pick` hands the files over with the binary.
    let picked = pick(&manifest, "x86_64-pc-windows-msvc", version("1.2.0")).unwrap();
    assert_eq!(picked.files, windows.files);
}

/// Every byte of an extra file entry is under the signature: a changed hash, size or name
/// is a signature error, never a parsed manifest.
#[test]
fn extra_files_are_covered_by_the_signature() {
    let key = test_key(7);
    let bytes = fixture("manifest-files.json");
    let signature = sign(&key, &bytes);
    let text = String::from_utf8(bytes).unwrap();
    for (from, to) in [
        ("2222222222", "2222222223"),
        ("\"size\": 100352", "\"size\": 100353"),
        ("\"name\": \"conpty.dll\"", "\"name\": \"OpenConsole.exe\""),
        (
            "x86_64-pc-windows-msvc/OpenConsole.exe",
            "x86_64-pc-windows-msvc/Other.exe",
        ),
    ] {
        assert!(text.contains(from), "{from}");
        let tampered = text.replacen(from, to, 1);
        assert!(
            matches!(
                verify_manifest(tampered.as_bytes(), &signature, &key.verifying_key()),
                Err(UpdateError::Signature)
            ),
            "{from} -> {to}"
        );
    }
}

fn windows_manifest(files: &str) -> Vec<u8> {
    format!(
        "{{\"version\":\"1.3.0\",\"targets\":{{\"x86_64-pc-windows-msvc\":{{\"url\":\"https://example.invalid/duskterm.exe\",\"sha256\":\"{}\",\"size\":10,\"files\":{files}}}}}}}",
        "a".repeat(64)
    )
    .into_bytes()
}

fn file_entry(name: &str) -> String {
    let name = name.replace('\\', "\\\\");
    format!(
        "{{\"name\":\"{name}\",\"url\":\"https://example.invalid/f\",\"sha256\":\"{}\",\"size\":5}}",
        "b".repeat(64)
    )
}

fn parse_signed(bytes: &[u8]) -> Result<dt_mod_updater::UpdateManifest, UpdateError> {
    let key = test_key(3);
    verify_manifest(bytes, &sign(&key, bytes), &key.verifying_key())
}

#[test]
fn extra_file_paths_and_devices_make_the_manifest_invalid() {
    for name in [
        "../conpty.dll",
        "..",
        ".",
        "",
        "sub/conpty.dll",
        "sub\\conpty.dll",
        "/conpty.dll",
        "C:\\Windows\\conpty.dll",
        "C:conpty.dll",
        "conpty.dll:stream",
        "conpty.dll/",
        "conpty.dll.",
        "conpty.dll ",
        "a|b",
        "a*b",
        "CON",
        "nul.txt",
        "Aux.dll",
        "COM1.dll",
        "lpt9",
    ] {
        let bytes = windows_manifest(&format!("[{}]", file_entry(name)));
        let result = parse_signed(&bytes);
        assert!(
            matches!(result, Err(UpdateError::Manifest(_))),
            "{name:?}: {result:?}"
        );
    }
}

/// A plain name this build does not install (a file of a later format) is skipped, never
/// written, and the rest of the manifest still updates.
#[test]
fn unknown_plain_names_are_skipped() {
    for name in [
        "duskterm.exe",
        "CONPTY.DLL",
        "openconsole.exe",
        "conpty.dll.old",
        "evil.dll",
        "COM10.dll",
    ] {
        let entries = format!("[{},{}]", file_entry(name), file_entry("conpty.dll"));
        let manifest = parse_signed(&windows_manifest(&entries)).unwrap();
        let names: Vec<&str> = manifest.targets["x86_64-pc-windows-msvc"]
            .files
            .iter()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(names, ["conpty.dll"], "{name}");
    }
    for name in ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"] {
        let bytes = windows_manifest(&format!("[{}]", file_entry(name)));
        assert_eq!(
            parse_signed(&bytes).unwrap().targets["x86_64-pc-windows-msvc"].files[0].name,
            name
        );
    }
    assert_eq!(
        dt_mod_updater::EXTRA_FILES,
        ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"]
    );
}

#[test]
fn extra_files_are_only_for_windows_targets() {
    let bytes = format!(
        "{{\"version\":\"1.3.0\",\"targets\":{{\"x86_64-unknown-linux-gnu\":{{\"url\":\"https://example.invalid/duskterm\",\"sha256\":\"{}\",\"size\":10,\"files\":[{}]}}}}}}",
        "a".repeat(64),
        file_entry("conpty.dll")
    );
    let result = parse_signed(bytes.as_bytes());
    assert!(
        matches!(result, Err(UpdateError::Manifest(_))),
        "{result:?}"
    );
    // An empty list is the same as none, on any target.
    let bytes = bytes.replace(&format!("[{}]", file_entry("conpty.dll")), "[]");
    assert!(parse_signed(bytes.as_bytes()).is_ok());
}

#[test]
fn extra_file_names_are_unique() {
    let entry = file_entry("conpty.dll");
    let result = parse_signed(&windows_manifest(&format!("[{entry},{entry}]")));
    assert!(
        matches!(result, Err(UpdateError::Manifest(_))),
        "{result:?}"
    );
    // Twice the same unknown name is refused too.
    let entry = file_entry("later.dll");
    let result = parse_signed(&windows_manifest(&format!("[{entry},{entry}]")));
    assert!(
        matches!(result, Err(UpdateError::Manifest(_))),
        "{result:?}"
    );
}

#[test]
fn extra_files_need_url_sha256_and_size() {
    let sha = "b".repeat(64);
    for entry in [
        format!("{{\"name\":\"conpty.dll\",\"sha256\":\"{sha}\",\"size\":5}}"),
        "{\"name\":\"conpty.dll\",\"url\":\"https://example.invalid/f\",\"size\":5}".to_owned(),
        format!(
            "{{\"name\":\"conpty.dll\",\"url\":\"https://example.invalid/f\",\"sha256\":\"{sha}\"}}"
        ),
        format!("{{\"url\":\"https://example.invalid/f\",\"sha256\":\"{sha}\",\"size\":5}}"),
        format!(
            "{{\"name\":\"conpty.dll\",\"url\":\"http://example.invalid/f\",\"sha256\":\"{sha}\",\"size\":5}}"
        ),
        format!(
            "{{\"name\":\"conpty.dll\",\"url\":\"https://example.invalid/f\",\"sha256\":\"{}\",\"size\":5}}",
            "B".repeat(64)
        ),
        format!(
            "{{\"name\":\"conpty.dll\",\"url\":\"https://example.invalid/f\",\"sha256\":\"{sha}\",\"size\":0}}"
        ),
    ] {
        let result = parse_signed(&windows_manifest(&format!("[{entry}]")));
        assert!(
            matches!(result, Err(UpdateError::Manifest(_))),
            "{entry}: {result:?}"
        );
    }
    // An empty list is the same as no list.
    let manifest = parse_signed(&windows_manifest("[]")).unwrap();
    let files = &manifest.targets["x86_64-pc-windows-msvc"].files;
    assert!(files.is_empty(), "{files:?}");
}

#[test]
fn prerelease_versions_parse_and_print() {
    for text in ["0.1.0", "1.2.3-a1", "1.2.3-b2", "1.2.3-rc10"] {
        assert_eq!(version(text).to_string(), text);
    }
    assert_eq!(
        version("1.2.3-rc10").pre,
        Some(Pre {
            kind: PreKind::Rc,
            n: 10
        })
    );
    assert_eq!(
        version("1.2.3-a1").pre.map(|pre| pre.kind),
        Some(PreKind::Alpha)
    );
    assert_eq!(
        version("1.2.3-b2").pre.map(|pre| pre.kind),
        Some(PreKind::Beta)
    );
}

#[test]
fn invalid_versions_are_refused() {
    for bad in [
        "v1.2.3",
        "1.2.3-rc",
        "1.2.3-rc0",
        "1.2.3-rc01",
        "1.2.3-rc.1",
        "1.2.3-c1",
        "1.2.3-rc1+b",
        "1.2.3-",
        "1.2.3-RC1",
        "01.2.3",
        "1.2",
        "canary",
    ] {
        assert!(bad.parse::<Version>().is_err(), "{bad:?}");
    }
}

#[test]
fn versions_order() {
    let order = [
        "1.2.3-a1",
        "1.2.3-a2",
        "1.2.3-b1",
        "1.2.3-rc2",
        "1.2.3-rc10",
        "1.2.3",
        "1.2.4-a1",
    ];
    for pair in order.windows(2) {
        assert!(
            version(pair[0]) < version(pair[1]),
            "{} < {}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn is_prerelease_only_with_a_suffix() {
    assert!(!version("1.2.3").is_prerelease());
    assert!(version("1.2.3-a1").is_prerelease());
    assert!(version("1.2.3-rc1").is_prerelease());
}
