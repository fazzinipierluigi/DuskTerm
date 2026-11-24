//! Login scripts of Tabby SSH profiles.
#![allow(clippy::unwrap_used)]

use dt_config::{Config, LoginScript};
use dt_mod_tabby_import::plan_import;

const FIXTURE: &str = r"
version: 1
profiles:
  - id: s
    type: ssh
    name: Scripted
    options:
      host: example.org
      user: dusk
      scripts:
        - expect: 'login:'
          send: dusk
        - expect: '[Pp]assword'
          send: secret
          isRegex: true
          optional: true
";

#[test]
fn login_scripts_are_imported() {
    let plan = plan_import(FIXTURE, &Config::default()).unwrap();
    let ssh = plan.config.profiles[0].ssh.as_ref().unwrap();
    assert_eq!(
        ssh.login_scripts,
        [
            LoginScript {
                expect: "login:".to_owned(),
                send: "dusk".to_owned(),
                regex: false,
                optional: false,
            },
            LoginScript {
                expect: "[Pp]assword".to_owned(),
                // A password prompt's answer goes to the secret store.
                send: "secret:script/tabby:s/1".to_owned(),
                regex: true,
                optional: true,
            },
        ]
    );
    assert!(
        !plan
            .report
            .adapted
            .iter()
            .any(|line| line.contains("login scripts")),
        "{:?}",
        plan.report.adapted
    );
}

#[test]
fn telnet_login_scripts_are_imported() {
    let yaml = "profiles:\n  - id: t\n    type: telnet\n    name: Switch\n    options:\n      host: 10.0.0.2\n      scripts:\n        - expect: 'Username:'\n          send: admin\n";
    let plan = plan_import(yaml, &Config::default()).unwrap();
    let telnet = plan.config.profiles[0].telnet.as_ref().unwrap();
    assert_eq!(telnet.login_scripts[0].send, "admin");
}
