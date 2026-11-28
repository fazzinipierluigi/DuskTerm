//! The known hosts store in the OpenSSH format, with `~/.ssh/known_hosts` read beside it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_ssh::{HostKey, HostKeyStatus, KnownHosts};
use russh::keys::PublicKeyBase64;
use russh::keys::ssh_key::{Algorithm, HashAlg};
use russh::keys::{PrivateKey, parse_public_key_base64};
use std::path::PathBuf;

/// A fixed Ed25519 public key, so hashed fixture lines can be written by `ssh-keygen -H`.
const BLOB: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
const BLOB_FINGERPRINT: &str = "SHA256:T7SvZ2cslqpPj6nKzitCBHHlpVF3r3MvLwmFL0fk0IE";

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dt-kh-openssh-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixed_key() -> HostKey {
    let parsed = parse_public_key_base64(BLOB).unwrap();
    assert_eq!(
        parsed.fingerprint(HashAlg::Sha256).to_string(),
        BLOB_FINGERPRINT
    );
    HostKey {
        algorithm: "ssh-ed25519".to_owned(),
        fingerprint: BLOB_FINGERPRINT.to_owned(),
        public_key: Some(BLOB.to_owned()),
    }
}

fn random_key() -> HostKey {
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let public = key.public_key();
    HostKey {
        algorithm: "ssh-ed25519".to_owned(),
        fingerprint: public.fingerprint(HashAlg::Sha256).to_string(),
        public_key: Some(public.public_key_base64()),
    }
}

#[test]
fn writes_openssh_lines() {
    let dir = dir("writes");
    let own = dir.join("known_hosts");
    let key = random_key();
    let blob = key.public_key.clone().unwrap();
    let mut known = KnownHosts::load_with_user(&own, None).unwrap();
    known.trust_key("Example.com", 22, &key).unwrap();
    known.trust_key("example.com", 2222, &key).unwrap();
    let text = std::fs::read_to_string(&own).unwrap();
    assert_eq!(
        text,
        format!("example.com ssh-ed25519 {blob}\n[example.com]:2222 ssh-ed25519 {blob}\n")
    );
    let again = KnownHosts::load_with_user(&own, None).unwrap();
    assert_eq!(
        again.status_of("example.com", 22, &key),
        HostKeyStatus::Known
    );
    assert_eq!(
        again.status_of("example.com", 2222, &key),
        HostKeyStatus::Known
    );
    assert_eq!(
        again.status_of("example.com", 2223, &key),
        HostKeyStatus::Unknown
    );
    // OpenSSH itself reads the file.
    for host in ["example.com", "[example.com]:2222"] {
        let Ok(output) = std::process::Command::new("ssh-keygen")
            .arg("-F")
            .arg(host)
            .arg("-f")
            .arg(&own)
            .output()
        else {
            return;
        };
        assert!(output.status.success(), "ssh-keygen -F {host}");
        assert!(String::from_utf8_lossy(&output.stdout).contains(&blob));
    }
}

#[test]
fn reads_hashed_hosts() {
    let dir = dir("hashed");
    let user = dir.join("user_known_hosts");
    std::fs::write(
        &user,
        format!(
            "# hashed by ssh-keygen -H\n\
             |1|IXpcxEa7cfvfdh9nNuViyiKivuo=|sb24Gf4ADXyAB3oIeglmhiN0W8k= ssh-ed25519 {BLOB}\n\
             |1|H5GkmCFe9Qd/spSxG7K903M9ZcQ=|1izbvHrdDxMRTv4QgvK2/GDMWqE= ssh-ed25519 {BLOB}\n"
        ),
    )
    .unwrap();
    let known = KnownHosts::load_with_user(&dir.join("known_hosts"), Some(&user)).unwrap();
    let key = fixed_key();
    assert_eq!(
        known.status_of("example.com", 22, &key),
        HostKeyStatus::Known
    );
    assert_eq!(
        known.status_of("example.com", 2222, &key),
        HostKeyStatus::Known
    );
    assert_eq!(
        known.status_of("example.org", 22, &key),
        HostKeyStatus::Unknown
    );
    assert_eq!(known.algorithms("example.com", 22), ["ssh-ed25519"]);
}

#[test]
fn host_patterns_lists_and_wildcards_match() {
    let dir = dir("patterns");
    let user = dir.join("user_known_hosts");
    std::fs::write(
        &user,
        format!("alpha,[beta]:2200,*.example.net,!bad.example.net ssh-ed25519 {BLOB} comment\n"),
    )
    .unwrap();
    let known = KnownHosts::load_with_user(&dir.join("known_hosts"), Some(&user)).unwrap();
    let key = fixed_key();
    assert_eq!(known.status_of("alpha", 22, &key), HostKeyStatus::Known);
    assert_eq!(known.status_of("beta", 2200, &key), HostKeyStatus::Known);
    assert_eq!(known.status_of("beta", 22, &key), HostKeyStatus::Unknown);
    assert_eq!(
        known.status_of("a.example.net", 22, &key),
        HostKeyStatus::Known
    );
    assert_eq!(
        known.status_of("bad.example.net", 22, &key),
        HostKeyStatus::Unknown
    );
}

#[test]
fn revoked_line_refuses() {
    let dir = dir("revoked");
    let user = dir.join("user_known_hosts");
    std::fs::write(
        &user,
        format!("example.com ssh-ed25519 {BLOB}\n@revoked * ssh-ed25519 {BLOB}\n"),
    )
    .unwrap();
    let own = dir.join("known_hosts");
    let mut known = KnownHosts::load_with_user(&own, Some(&user)).unwrap();
    let key = fixed_key();
    assert_eq!(
        known.status_of("example.com", 22, &key),
        HostKeyStatus::Revoked
    );
    assert_eq!(known.status_of("other", 22, &key), HostKeyStatus::Revoked);
    assert!(known.trust_key("other", 22, &key).is_err());
    assert!(!own.exists());
    // A fingerprint-only key is refused too: the fingerprint is the revoked key's.
    assert_eq!(
        known.status("other", 22, BLOB_FINGERPRINT),
        HostKeyStatus::Revoked
    );
}

#[test]
fn cert_authority_line_ignored() {
    let dir = dir("ca");
    let user = dir.join("user_known_hosts");
    std::fs::write(
        &user,
        format!("@cert-authority *.example.com ssh-ed25519 {BLOB}\n"),
    )
    .unwrap();
    let known = KnownHosts::load_with_user(&dir.join("known_hosts"), Some(&user)).unwrap();
    let key = fixed_key();
    assert_eq!(
        known.status_of("a.example.com", 22, &key),
        HostKeyStatus::Unknown
    );
    assert_eq!(known.algorithms("a.example.com", 22), Vec::<&str>::new());
}

#[test]
fn user_file_is_read_only() {
    let dir = dir("read-only");
    let user = dir.join("user_known_hosts");
    let original = format!("# mine\nexample.com ssh-ed25519 {BLOB}\n");
    std::fs::write(&user, &original).unwrap();
    let own = dir.join("known_hosts");
    let mut known = KnownHosts::load_with_user(&own, Some(&user)).unwrap();
    // A key the user file trusts is known, and trusting it again writes nothing.
    known.trust_key("example.com", 22, &fixed_key()).unwrap();
    assert!(!own.exists());
    let fresh = random_key();
    known.trust_key("new.example.com", 22, &fresh).unwrap();
    assert_eq!(std::fs::read_to_string(&user).unwrap(), original);
    let text = std::fs::read_to_string(&own).unwrap();
    assert_eq!(
        text,
        format!(
            "new.example.com ssh-ed25519 {}\n",
            fresh.public_key.unwrap()
        )
    );
}

#[test]
fn own_file_wins_over_user_file() {
    let dir = dir("own-wins");
    let user = dir.join("user_known_hosts");
    std::fs::write(&user, format!("example.com ssh-ed25519 {BLOB}\n")).unwrap();
    let own = dir.join("known_hosts");
    let mine = random_key();
    std::fs::write(
        &own,
        format!(
            "example.com ssh-ed25519 {}\n",
            mine.public_key.clone().unwrap()
        ),
    )
    .unwrap();
    let known = KnownHosts::load_with_user(&own, Some(&user)).unwrap();
    assert_eq!(
        known.status_of("example.com", 22, &mine),
        HostKeyStatus::Known
    );
    let user_key = fixed_key();
    assert_eq!(
        known.status_of("example.com", 22, &user_key),
        HostKeyStatus::Changed
    );
    assert_eq!(
        known.conflicting("example.com", 22, &user_key),
        Some(mine.fingerprint.as_str())
    );
}

#[test]
fn conflicting_sees_user_file_keys() {
    let dir = dir("conflicting");
    let user = dir.join("user_known_hosts");
    std::fs::write(&user, format!("example.com ssh-ed25519 {BLOB}\n")).unwrap();
    let known = KnownHosts::load_with_user(&dir.join("known_hosts"), Some(&user)).unwrap();
    let other = random_key();
    assert_eq!(
        known.status_of("example.com", 22, &other),
        HostKeyStatus::Changed
    );
    assert_eq!(
        known.conflicting("example.com", 22, &other),
        Some(BLOB_FINGERPRINT)
    );
}

#[test]
fn legacy_fingerprint_line_upgrades_on_match() {
    let dir = dir("legacy");
    let own = dir.join("known_hosts");
    let typed = random_key();
    std::fs::write(
        &own,
        format!(
            "example.com:22 {} ssh-ed25519\nother:2222 SHA256:x\nuntyped:2200 {BLOB_FINGERPRINT}\n",
            typed.fingerprint
        ),
    )
    .unwrap();
    let mut known = KnownHosts::load_with_user(&own, None).unwrap();
    assert_eq!(
        known.status_of("example.com", 22, &typed),
        HostKeyStatus::Known
    );
    known.trust_key("example.com", 22, &typed).unwrap();
    known.trust_key("untyped", 2200, &fixed_key()).unwrap();
    let text = std::fs::read_to_string(&own).unwrap();
    assert_eq!(
        text,
        format!(
            "example.com ssh-ed25519 {}\nother:2222 SHA256:x\n[untyped]:2200 ssh-ed25519 {BLOB}\n",
            typed.public_key.clone().unwrap()
        )
    );
    let again = KnownHosts::load_with_user(&own, None).unwrap();
    assert_eq!(
        again.status_of("example.com", 22, &typed),
        HostKeyStatus::Known
    );
    assert_eq!(
        again.status("other", 2222, "SHA256:x"),
        HostKeyStatus::Known
    );
}

#[test]
fn tabby_import_fingerprints_still_match() {
    let dir = dir("tabby");
    let own = dir.join("known_hosts");
    let full = random_key();
    let imported = HostKey {
        public_key: None,
        ..full.clone()
    };
    let mut known = KnownHosts::load_with_user(&own, None).unwrap();
    known.trust_key("example.com", 22, &imported).unwrap();
    known
        .trust("untyped.example.com", 22, "SHA256:untyped")
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&own).unwrap(),
        format!(
            "example.com:22 {} ssh-ed25519\nuntyped.example.com:22 SHA256:untyped\n",
            full.fingerprint
        )
    );
    let again = KnownHosts::load_with_user(&own, None).unwrap();
    assert_eq!(
        again.status_of("example.com", 22, &full),
        HostKeyStatus::Known
    );
    assert_eq!(
        again.status("untyped.example.com", 22, "SHA256:untyped"),
        HostKeyStatus::Known
    );
}

#[test]
fn corrupt_user_file_is_skipped() {
    let dir = dir("corrupt");
    let user = dir.join("user_known_hosts");
    let mut bytes = b"\xff\xfe\x00garbage\n".to_vec();
    bytes.extend_from_slice(b"broken ssh-ed25519 not*base64\n");
    bytes.extend_from_slice(b"onlyhost\n");
    bytes.extend_from_slice(b"@revoked\n");
    bytes.extend_from_slice(format!("example.com ssh-ed25519 {BLOB}\n").as_bytes());
    std::fs::write(&user, bytes).unwrap();
    let own = dir.join("known_hosts");
    let known = KnownHosts::load_with_user(&own, Some(&user)).unwrap();
    assert_eq!(
        known.status_of("example.com", 22, &fixed_key()),
        HostKeyStatus::Known
    );
    assert_eq!(known.algorithms("broken", 22), Vec::<&str>::new());
    // A user file that cannot be read at all is skipped too.
    let unreadable = KnownHosts::load_with_user(&own, Some(&dir)).unwrap();
    assert_eq!(
        unreadable.status_of("example.com", 22, &fixed_key()),
        HostKeyStatus::Unknown
    );
}

#[test]
fn blob_of_another_key_is_refused() {
    let dir = dir("mismatch");
    let own = dir.join("known_hosts");
    let mut known = KnownHosts::load_with_user(&own, None).unwrap();
    let approved = random_key();
    let forged = HostKey {
        public_key: Some(BLOB.to_owned()),
        ..approved.clone()
    };
    assert!(known.trust_key("example.com", 22, &forged).is_err());
    assert!(!own.exists());
    assert_eq!(
        known.status_of("example.com", 22, &approved),
        HostKeyStatus::Unknown
    );
    // A legacy line is not upgraded with another key's blob either.
    std::fs::write(
        &own,
        format!("example.com:22 {} ssh-ed25519\n", approved.fingerprint),
    )
    .unwrap();
    let mut known = KnownHosts::load_with_user(&own, None).unwrap();
    assert!(known.trust_key("example.com", 22, &forged).is_err());
    assert_eq!(
        std::fs::read_to_string(&own).unwrap(),
        format!("example.com:22 {} ssh-ed25519\n", approved.fingerprint)
    );
}

#[test]
fn undecodable_blob_is_refused() {
    let dir = dir("undecodable");
    let own = dir.join("known_hosts");
    let mut known = KnownHosts::load_with_user(&own, None).unwrap();
    let broken = HostKey {
        public_key: Some("not*base64".to_owned()),
        ..random_key()
    };
    assert!(known.trust_key("example.com", 22, &broken).is_err());
    assert!(!own.exists());
    assert_eq!(
        known.status_of("example.com", 22, &broken),
        HostKeyStatus::Unknown
    );
}

#[test]
fn changed_key_names_the_user_file() {
    let dir = dir("changed-user");
    let user = dir.join("user_known_hosts");
    std::fs::write(&user, format!("example.com ssh-ed25519 {BLOB}\n")).unwrap();
    let own = dir.join("known_hosts");
    let mut known = KnownHosts::load_with_user(&own, Some(&user)).unwrap();
    let other = random_key();
    assert_eq!(
        known.status_of("example.com", 22, &other),
        HostKeyStatus::Changed
    );
    assert!(known.conflict_in_user_file("example.com", 22, &other));
    // A key the own file holds is not the user file's to fix.
    let mine = random_key();
    known.trust_key("own.example.com", 22, &mine).unwrap();
    assert_eq!(
        known.status_of("own.example.com", 22, &other),
        HostKeyStatus::Changed
    );
    assert!(!known.conflict_in_user_file("own.example.com", 22, &other));
    // No conflict at all.
    assert!(!known.conflict_in_user_file("example.com", 22, &fixed_key()));
}
