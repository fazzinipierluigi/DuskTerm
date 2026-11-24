//! Environment variables of Tabby local profiles.
#![allow(clippy::unwrap_used)]

use dt_config::Config;
use dt_mod_tabby_import::{env_reference, is_secret_name, plan_import};

const FIXTURE: &str = r"
version: 1
profiles:
  - id: dev
    type: local
    name: Dev
    options:
      command: bash
      env:
        EDITOR: vim
        GITHUB_TOKEN: ghp_secret
        DB_PASSWORD: hunter2
";

#[test]
fn plain_values_are_imported_as_tabby_does() {
    let plan = plan_import(FIXTURE, &Config::default()).unwrap();
    let env = &plan.config.profiles[0].env;
    assert_eq!(env.get("EDITOR").map(String::as_str), Some("vim"));
}

#[test]
fn secret_values_become_references() {
    let plan = plan_import(FIXTURE, &Config::default()).unwrap();
    let profile = &plan.config.profiles[0];
    assert_eq!(
        profile.env.get("GITHUB_TOKEN").map(String::as_str),
        Some(env_reference("tabby:dev", "GITHUB_TOKEN").as_str())
    );
    let names: Vec<&str> = plan
        .report
        .env_secrets
        .iter()
        .map(|secret| secret.name.as_str())
        .collect();
    assert_eq!(names, ["DB_PASSWORD", "GITHUB_TOKEN"]);
    assert_eq!(plan.report.env_secrets[1].value(), "ghp_secret");
    assert_eq!(plan.report.env_secrets[1].profile_id, "tabby:dev");
    let config = toml::to_string(&plan.config).unwrap();
    assert!(!config.contains("ghp_secret") && !config.contains("hunter2"));
}

#[test]
fn secrets_never_appear_in_debug_output() {
    let plan = plan_import(FIXTURE, &Config::default()).unwrap();
    let shown = format!("{:?}", plan.report.env_secrets);
    assert!(!shown.contains("ghp_secret"), "{shown}");
}

#[test]
fn secret_names() {
    for name in [
        "GITHUB_TOKEN",
        "api_key",
        "DB_PASSWORD",
        "AWS_SECRET_ACCESS_KEY",
        "SSHPASS",
        "HTTP_AUTH",
        "NPM_CREDENTIALS",
    ] {
        assert!(is_secret_name(name), "{name}");
    }
    for name in ["EDITOR", "PATH", "LANG", "KEYBOARD_LAYOUT_DIR", "MONKEY"] {
        assert!(!is_secret_name(name), "{name}");
    }
}
