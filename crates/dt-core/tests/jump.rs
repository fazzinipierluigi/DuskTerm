//! Jump host chains, as Tabby's `jumpHost`.
#![allow(clippy::unwrap_used, clippy::assert_is_empty)]

use dt_config::{Config, ProfileConfig, SshProfile};
use dt_core::jump::{JumpError, jump_chain};

fn ssh(id: &str, jump: Option<&str>) -> ProfileConfig {
    ProfileConfig {
        id: id.to_owned(),
        name: id.to_owned(),
        ssh: Some(SshProfile {
            host: format!("{id}.test"),
            jump_host: jump.map(str::to_owned),
            ..SshProfile::default()
        }),
        ..ProfileConfig::default()
    }
}

fn config(profiles: Vec<ProfileConfig>) -> Config {
    Config {
        profiles,
        ..Config::default()
    }
}

#[test]
fn chain_lists_hops_from_the_first_one_to_connect() {
    let config = config(vec![
        ssh("target", Some("inner")),
        ssh("inner", Some("outer")),
        ssh("outer", None),
    ]);
    let ids: Vec<String> = jump_chain(&config, "target")
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(ids, ["outer", "inner"]);
    assert!(jump_chain(&config, "outer").unwrap().is_empty());
}

#[test]
fn jump_chain_loop_is_refused() {
    let config = config(vec![ssh("a", Some("b")), ssh("b", Some("a"))]);
    assert_eq!(
        jump_chain(&config, "a"),
        Err(JumpError::Loop("a".to_owned()))
    );
    let selfish = self::config(vec![ssh("a", Some("a"))]);
    assert_eq!(
        jump_chain(&selfish, "a"),
        Err(JumpError::Loop("a".to_owned()))
    );
}

#[test]
fn missing_or_non_ssh_jump_host_is_reported() {
    let missing = config(vec![ssh("a", Some("gone"))]);
    assert_eq!(
        jump_chain(&missing, "a"),
        Err(JumpError::Missing("gone".to_owned()))
    );
    let mut telnet = ssh("t", None);
    telnet.ssh = None;
    let wrong = config(vec![ssh("a", Some("t")), telnet]);
    assert_eq!(
        jump_chain(&wrong, "a"),
        Err(JumpError::NotSsh("t".to_owned()))
    );
}
