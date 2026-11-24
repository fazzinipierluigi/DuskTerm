//! Which of Tabby's keychain entries hold the password of an imported SSH profile.
#![allow(clippy::unwrap_used)]

use dt_config::Config;
use dt_mod_tabby_import::{keychain_lookups, plan_import};

const FIXTURE: &str = r"
version: 1
profiles:
  - id: a
    type: ssh
    name: With port
    options:
      host: example.org
      port: 2222
      user: dusk
  - id: b
    type: ssh
    name: Default port
    options:
      host: Box.Example.org
      user: root
  - id: c
    type: local
    name: Shell
    options:
      command: bash
";

#[test]
fn every_imported_ssh_profile_is_looked_up() {
    let plan = plan_import(FIXTURE, &Config::default()).unwrap();
    let lookups = keychain_lookups(&plan.config);
    assert_eq!(lookups.len(), 2);
    let first = &lookups[0];
    assert_eq!(first.account, "dusk");
    // Tabby names the entry with the port when the profile sets one.
    assert_eq!(
        first.services,
        vec![
            "ssh@example.org:2222".to_owned(),
            "ssh@example.org".to_owned()
        ]
    );
    assert_eq!((first.host.as_str(), first.port), ("example.org", 2222));
    let second = &lookups[1];
    assert_eq!(second.account, "root");
    assert_eq!(
        second.services,
        vec![
            "ssh@Box.Example.org:22".to_owned(),
            "ssh@Box.Example.org".to_owned()
        ]
    );
}

#[test]
fn profiles_not_from_tabby_are_left_alone() {
    let mut config = Config::default();
    let mut own = plan_import(FIXTURE, &Config::default())
        .unwrap()
        .config
        .profiles[0]
        .clone();
    own.id = "mine".to_owned();
    config.profiles.push(own);
    assert_eq!(keychain_lookups(&config), Vec::new());
}
