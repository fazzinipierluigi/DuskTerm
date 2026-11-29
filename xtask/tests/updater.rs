//! Updater key generation and manifest signing, in throwaway directories.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_updater::{VerifyingKey, verify_manifest};
use std::fs;
use std::path::PathBuf;
use xtask::updater::{KeyError, key_path, keygen, rust_array, sign_manifest};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dt-updater-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn manifest_file(dir: &std::path::Path) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join("latest.json");
    fs::write(
        &path,
        format!(
            r#"{{"version":"3.4.5","targets":{{"x86_64-unknown-linux-gnu":{{"url":"https://a.invalid/d","sha256":"{}","size":9}}}}}}"#,
            "0".repeat(64)
        ),
    )
    .unwrap();
    path
}

#[test]
fn keygen_writes_a_private_file_and_refuses_to_overwrite() {
    let dir = scratch("keygen").join(".private");
    let public = keygen(&dir, "dev").unwrap();
    let path = key_path(&dir, "dev").unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len(), 32);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    let before = fs::read(&path).unwrap();
    assert!(matches!(keygen(&dir, "dev"), Err(KeyError::Exists(_))));
    assert_eq!(fs::read(&path).unwrap(), before);
    VerifyingKey::from_bytes(&public).unwrap();
    assert_ne!(keygen(&dir, "release").unwrap(), public);
    assert!(matches!(
        keygen(&dir, "other"),
        Err(KeyError::UnknownName(_))
    ));
}

#[test]
fn signed_manifest_verifies_with_the_public_key() {
    let dir = scratch("sign");
    let private = dir.join(".private");
    let public = keygen(&private, "release").unwrap();
    let manifest = manifest_file(&dir);
    let (sig, version) =
        sign_manifest(&key_path(&private, "release").unwrap(), &manifest, &public).unwrap();
    assert_eq!(sig, dir.join("latest.json.sig"));
    assert_eq!(version.to_string(), "3.4.5");
    let signature: [u8; 64] = fs::read(&sig).unwrap().try_into().unwrap();
    let bytes = fs::read(&manifest).unwrap();
    verify_manifest(
        &bytes,
        &signature,
        &VerifyingKey::from_bytes(&public).unwrap(),
    )
    .unwrap();
}

#[test]
fn sign_refuses_a_key_that_is_not_the_embedded_one() {
    let dir = scratch("wrong");
    let private = dir.join(".private");
    keygen(&private, "dev").unwrap();
    let manifest = manifest_file(&dir);
    assert!(matches!(
        sign_manifest(&key_path(&private, "dev").unwrap(), &manifest, &[0; 32]),
        Err(KeyError::WrongKey(_))
    ));
    assert!(!dir.join("latest.json.sig").exists());
}

#[test]
fn sign_refuses_an_invalid_manifest() {
    let dir = scratch("invalid");
    let private = dir.join(".private");
    let public = keygen(&private, "dev").unwrap();
    let manifest = dir.join("bad.json");
    fs::write(&manifest, br#"{"version":"v1.0.0","targets":{}}"#).unwrap();
    assert!(matches!(
        sign_manifest(&key_path(&private, "dev").unwrap(), &manifest, &public),
        Err(KeyError::Manifest(_))
    ));
    assert!(!dir.join("bad.json.sig").exists());
}

#[cfg(unix)]
#[test]
fn sign_refuses_a_key_readable_by_others() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("mode");
    let private = dir.join(".private");
    let public = keygen(&private, "dev").unwrap();
    let key = key_path(&private, "dev").unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    let manifest = manifest_file(&dir);
    assert!(matches!(
        sign_manifest(&key, &manifest, &public),
        Err(KeyError::Permissions(_))
    ));
}

#[test]
fn public_key_prints_as_a_rust_array() {
    let text = rust_array(&[0xab; 32]);
    assert!(text.starts_with("[0xab, 0xab"));
    assert_eq!(text.matches("0xab").count(), 32);
}

#[test]
fn release_manifest_lists_every_target_and_the_windows_bundle() {
    use xtask::updater::{UPDATE_ASSETS, release_manifest};
    let dir = scratch("release-manifest");
    fs::create_dir_all(&dir).unwrap();
    for (asset, _, binary, bundle) in UPDATE_ASSETS {
        let mut files = vec![binary];
        if bundle {
            files.extend(dt_mod_updater::EXTRA_FILES);
        }
        for file in files {
            fs::write(
                dir.join(format!("duskterm-update-{asset}-{file}")),
                format!("{asset} {file}"),
            )
            .unwrap();
        }
    }
    let base = "https://github.com/o/r/releases/download/1.4.0";
    let (bytes, manifest) = release_manifest("1.4.0", &format!("{base}/"), &dir).unwrap();
    assert_eq!(manifest.version.to_string(), "1.4.0");
    assert_eq!(manifest.targets.len(), 3);
    let linux = &manifest.targets["x86_64-unknown-linux-gnu"].files;
    assert!(linux.is_empty(), "{linux:?}");
    for target in ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"] {
        let names: Vec<&str> = manifest.targets[target]
            .files
            .iter()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(names, dt_mod_updater::EXTRA_FILES, "{target}");
    }
    let arm = &manifest.targets["aarch64-pc-windows-msvc"];
    assert_eq!(
        arm.files[0].url,
        format!("{base}/duskterm-update-windows-arm64-conpty.dll")
    );
    assert_eq!(arm.files[0].size, "windows-arm64 conpty.dll".len() as u64);
    assert_eq!(
        arm.url,
        format!("{base}/duskterm-update-windows-arm64-duskterm.exe")
    );
    assert!(bytes.ends_with(b"}\n"));
    // The owner rebuilds it to check the release before signing: same files, same bytes.
    assert_eq!(
        release_manifest("1.4.0", &format!("{base}/"), &dir)
            .unwrap()
            .0,
        bytes
    );
    // A Windows bundle file missing fails the whole manifest.
    fs::remove_file(dir.join("duskterm-update-windows-x86_64-OpenConsole.exe")).unwrap();
    assert!(matches!(
        release_manifest("1.4.0", base, &dir),
        Err(KeyError::Io { .. })
    ));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ci_key_name_is_known() {
    assert_eq!(
        xtask::updater::embedded_public_key("ci").unwrap(),
        dt_mod_updater::CI_PUBLIC_KEY
    );
    assert!(xtask::updater::KEY_NAMES.contains(&"ci"));
}

/// The release's signing job checks update.json against `packaging/release/feeds.py`, which
/// lists the update files again (it runs no cargo): both lists must stay the same.
#[test]
fn feeds_py_lists_the_same_update_files() {
    let feeds = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../packaging/release/feeds.py"),
    )
    .unwrap();
    for (asset, target, binary, bundle) in xtask::updater::UPDATE_ASSETS {
        let line = format!(
            "(\"{asset}\", \"{binary}\", {})",
            if bundle { "True" } else { "False" }
        );
        assert!(feeds.contains(&line), "{line}");
        assert!(feeds.contains(&format!("\"{target}\"")), "{target}");
    }
    for file in dt_mod_updater::EXTRA_FILES {
        assert!(feeds.contains(&format!("\"{file}\"")), "{file}");
    }
}
