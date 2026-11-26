//! Release validation against a real local repository and bare origin.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use xtask::release_check::{
    CheckRun, REQUIRED_CHECKS, ReleaseError, check_release, ci_green, release_key_check, valid_tag,
};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit_version(dir: &Path, version: &str) -> String {
    fs::write(
        dir.join("Cargo.toml"),
        format!("[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"{version}\"\n"),
    )
    .unwrap();
    git(dir, &["add", "Cargo.toml"]);
    git(dir, &["commit", "-m", &format!("version {version}")]);
    git(dir, &["rev-parse", "HEAD"])
}

fn repo(name: &str) -> (PathBuf, String) {
    let base = std::env::temp_dir().join(format!("dt-release-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let (origin, work) = (base.join("origin.git"), base.join("work"));
    fs::create_dir_all(&origin).unwrap();
    fs::create_dir_all(&work).unwrap();
    git(&origin, &["init", "--bare", "-b", "main"]);
    git(&work, &["init", "-b", "main"]);
    git(
        &work,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    let sha = commit_version(&work, "1.2.3");
    git(&work, &["push", "origin", "main"]);
    (work, sha)
}

#[test]
fn accepts_plain_semver() {
    assert!(valid_tag("0.1.0"));
    assert!(valid_tag("1.4.2"));
    assert!(valid_tag("10.20.30"));
    let (work, sha) = repo("ok");
    check_release(&work, "1.2.3", &sha, "origin/main").unwrap();
}

#[test]
fn rejects_v_prefix() {
    assert!(!valid_tag("v1.2.3"));
    let (work, sha) = repo("prefix");
    assert!(matches!(
        check_release(&work, "v1.2.3", &sha, "origin/main"),
        Err(ReleaseError::InvalidTag(_))
    ));
}

#[test]
fn rejects_two_part() {
    assert!(!valid_tag("1.4"));
    assert!(!valid_tag("1.2.3.4"));
    assert!(!valid_tag(""));
    assert!(!valid_tag("1..3"));
}

#[test]
fn rejects_prerelease() {
    assert!(!valid_tag("1.4.2-rc1"));
    assert!(!valid_tag("1.4.2+build"));
    assert!(!valid_tag("1.4.2\n"));
    assert!(!valid_tag("١.٢.٣"));
}

#[test]
fn leading_zeros_are_refused_as_in_semver() {
    for tag in ["01.2.3", "1.02.3", "1.2.03", "00.0.0"] {
        assert!(!valid_tag(tag), "{tag}");
    }
    assert!(valid_tag("0.0.0"));
    assert!(valid_tag("10.0.100"));
}

#[test]
fn rejects_commit_not_on_main() {
    let (work, _) = repo("branch");
    git(&work, &["checkout", "-b", "develop"]);
    let sha = commit_version(&work, "1.2.4");
    assert!(matches!(
        check_release(&work, "1.2.4", &sha, "origin/main"),
        Err(ReleaseError::NotOnMain { .. })
    ));
}

#[test]
fn rejects_version_mismatch() {
    let (work, sha) = repo("mismatch");
    assert!(matches!(
        check_release(&work, "1.2.4", &sha, "origin/main"),
        Err(ReleaseError::VersionMismatch { .. })
    ));
}

fn run(name: &str, conclusion: &str, started_at: &str) -> CheckRun {
    CheckRun {
        name: name.to_owned(),
        status: "completed".to_owned(),
        conclusion: Some(conclusion.to_owned()),
        started_at: started_at.to_owned(),
    }
}

fn all_green() -> Vec<CheckRun> {
    REQUIRED_CHECKS
        .iter()
        .map(|name| run(name, "success", "2026-11-23T10:00:00Z"))
        .collect()
}

#[test]
fn ci_gate_accepts_all_required_jobs() {
    ci_green(&all_green()).unwrap();
}

#[test]
fn ci_gate_rejects_missing_job_even_with_duplicates() {
    let mut runs = all_green();
    runs.retain(|check| check.name != "ci-budgets");
    runs.push(run("ci-deny", "success", "2026-11-23T11:00:00Z"));
    assert!(matches!(ci_green(&runs), Err(ReleaseError::CiNotGreen(_))));
}

#[test]
fn ci_gate_uses_latest_attempt() {
    let mut runs = all_green();
    runs.push(run("ci-deny", "failure", "2026-11-23T11:00:00Z"));
    assert!(matches!(ci_green(&runs), Err(ReleaseError::CiNotGreen(_))));
    runs.push(run("ci-deny", "success", "2026-11-23T12:00:00Z"));
    ci_green(&runs).unwrap();
}

#[test]
fn release_key_check_refuses_only_the_development_key() {
    let (dev, release) = ([1_u8; 32], [2_u8; 32]);
    assert!(matches!(
        release_key_check(&dev, &dev),
        Err(ReleaseError::DevKeyEmbedded)
    ));
    release_key_check(&release, &dev).unwrap();
}

/// Today the build embeds the development key, so the release check must refuse it.
/// Switching `PUBLIC_KEY` to `RELEASE_PUBLIC_KEY` makes the same test require a pass.
#[test]
fn release_key_is_embedded() {
    let result = xtask::release_check::release_key_is_embedded();
    if dt_mod_updater::PUBLIC_KEY == dt_mod_updater::DEV_PUBLIC_KEY {
        let message = result.unwrap_err().to_string();
        assert_eq!(
            message,
            "development key embedded: set PUBLIC_KEY = RELEASE_PUBLIC_KEY in crates/modules/updater/src/manifest.rs"
        );
    } else {
        result.unwrap();
    }
}
