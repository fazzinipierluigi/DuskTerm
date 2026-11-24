//! Redaction and audit log. All secrets here are made-up fixtures.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_ai::audit::{AuditEntry, AuditLog};
use dt_mod_ai::redact::Redactor;
use std::fs;

fn fake(parts: &[&str]) -> String {
    parts.concat()
}

#[test]
fn removes_vault_secrets() {
    let redactor = Redactor::new(&["hunter2-from-vault".to_owned()], &[]);
    let out = redactor.redact("login with hunter2-from-vault now");
    assert!(!out.contains("hunter2"), "{out}");
    assert!(out.contains("login with"));
}

#[test]
fn longest_secret_wins_and_short_values_are_ignored() {
    let redactor = Redactor::new(
        &["abcd".to_owned(), "abcdefgh".to_owned(), "a".to_owned()],
        &[],
    );
    let out = redactor.redact("x abcdefgh y a z");
    assert!(!out.contains("efgh"), "{out}");
    assert!(
        out.contains(" a z"),
        "one-letter values must not shred text: {out}"
    );
}

#[test]
fn removes_sensitive_environment_values() {
    let env = vec![
        ("API_TOKEN".to_owned(), "env-value-123456".to_owned()),
        ("DB_PASSWORD".to_owned(), "another-value-99".to_owned()),
        ("EDITOR".to_owned(), "vim".to_owned()),
    ];
    let out = Redactor::new(&[], &env).redact("env-value-123456 another-value-99 vim");
    assert!(
        !out.contains("env-value") && !out.contains("another-value"),
        "{out}"
    );
    assert!(out.contains("vim"));
}

#[test]
fn removes_token_patterns() {
    let redactor = Redactor::new(&[], &[]);
    for secret in [
        fake(&["AKIA", "IOSFODNN7EXAMPLE"]),
        fake(&["ghp_", "abcdefghijklmnopqrstuvwxyz0123456789"]),
        fake(&["github_pat_", "11ABCDEFG0abcdefghijkl_mnopqrstuvwxyz"]),
        fake(&["sk-ant-", "api03-abcdefghijklmnopqrstuvwxyz"]),
        fake(&["sk-", "abcdefghijklmnopqrstuvwxyz012345"]),
        fake(&["xoxb-", "123456789012-abcdefghijkl"]),
        fake(&[
            "eyJhbGciOiJIUzI1NiJ9",
            ".eyJzdWIiOiIxMjM0In0",
            ".abcdefghijklmnop",
        ]),
    ] {
        let out = redactor.redact(&format!("value {secret} end"));
        assert!(!out.contains(&secret), "{out}");
        assert!(out.contains("value") && out.contains("end"), "{out}");
    }
}

#[test]
fn removes_assignments_and_auth_headers() {
    let redactor = Redactor::new(&[], &[]);
    for (text, secret) in [
        ("password=opensesame1", "opensesame1"),
        ("PASSWORD: opensesame2", "opensesame2"),
        ("api_key = \"opensesame3\"", "opensesame3"),
        ("Authorization: Bearer opensesame4", "opensesame4"),
        ("https://user:opensesame5@example.test/repo", "opensesame5"),
    ] {
        let out = redactor.redact(text);
        assert!(!out.contains(secret), "{out}");
    }
}

#[test]
fn removes_private_key_blocks() {
    let block = format!(
        "before\n-----BEGIN {0} PRIVATE KEY-----\nabc123\ndef456\n-----END {0} PRIVATE KEY-----\nafter",
        "OPENSSH"
    );
    let out = Redactor::new(&[], &[]).redact(&block);
    assert!(
        !out.contains("abc123") && out.contains("before") && out.contains("after"),
        "{out}"
    );
    let cut = format!("-----BEGIN {} PRIVATE KEY-----\nabc123", "RSA");
    assert!(
        !Redactor::new(&[], &[]).redact(&cut).contains("abc123"),
        "an unterminated key is still secret"
    );
}

#[test]
fn ordinary_output_is_unchanged() {
    let text = "error[E0308]: mismatched types at src/main.rs:10\ncommit 9f2c1ab tokenizer update";
    assert_eq!(Redactor::new(&[], &[]).redact(text), text);
}

fn entry(detail: &str) -> AuditEntry {
    AuditEntry {
        tool: "run_command".to_owned(),
        pane: Some("1".to_owned()),
        host: Some("local".to_owned()),
        decision: "approved".to_owned(),
        detail: detail.to_owned(),
    }
}

#[test]
fn audit_log_appends_private_redacted_lines() {
    let dir = std::env::temp_dir().join(format!("dt-audit-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("nested").join("ai-audit.jsonl");
    let redactor = Redactor::new(&["super-secret-value".to_owned()], &[]);
    let mut log = AuditLog::open(&path, redactor).unwrap();
    log.record(&entry("cmd --token super-secret-value"))
        .unwrap();
    log.record(&entry("line\nbreak")).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(!text.contains("super-secret-value"), "{text}");
    assert_eq!(text.lines().count(), 2, "a newline must not forge an entry");
    for line in text.lines() {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(value["tool"], "run_command");
        assert!(value["time"].is_u64());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    drop(log);
    let mut reopened = AuditLog::open(&path, Redactor::new(&[], &[])).unwrap();
    reopened.record(&entry("third")).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 3);
}

#[test]
fn every_built_in_pattern_compiles() {
    assert_eq!(
        dt_mod_ai::redact::compiled_pattern_count(),
        dt_mod_ai::redact::PATTERN_COUNT
    );
}

#[test]
fn removes_more_credential_forms() {
    let redactor = Redactor::new(
        &[],
        &[
            ("MYSQL_PWD".to_owned(), "mysql-env-value".to_owned()),
            ("DB_PASS".to_owned(), "db-env-value".to_owned()),
        ],
    );
    for (text, secret) in [
        ("mysql-env-value", "mysql-env-value"),
        ("db-env-value", "db-env-value"),
        ("tool --password hunter2x", "hunter2x"),
        ("mysql -u root -phunter3x db", "hunter3x"),
        ("Cookie: session=abcdef123456", "abcdef123456"),
        ("password=\"my long phrase\"", "long phrase"),
        ("password=ab,cd;ef", "cd;ef"),
    ] {
        let out = redactor.redact(text);
        assert!(!out.contains(secret), "{out}");
    }
    let pgp = format!(
        "-----BEGIN PGP {} KEY BLOCK-----\nabc123\n-----END PGP {} KEY BLOCK-----",
        "PRIVATE", "PRIVATE"
    );
    assert!(!redactor.redact(&pgp).contains("abc123"));
}

#[test]
fn secrets_split_by_wrapping_or_color_are_removed() {
    let redactor = Redactor::new(&["wrapped-secret-value".to_owned()], &[]);
    for text in [
        "wrapped-sec\nret-value",
        "wrapped-sec\r\nret-value",
        "wrapped\u{1b}[31m-secret\u{1b}[0m-value",
    ] {
        let out = redactor.redact(text);
        assert!(
            !out.contains("ret-value") && !out.contains("-value"),
            "{out:?}"
        );
    }
}
