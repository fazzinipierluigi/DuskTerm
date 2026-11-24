//! Planning an import from a Tabby configuration.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::needless_raw_string_hashes
)]

use dt_config::{Config, ProfileConfig, RightClick, TabsLocation};
use dt_mod_tabby_import::{ImportError, plan_import};

const FIXTURE: &str = r##"
version: 1
appearance:
  tabsLocation: left
  flexTabs: true
terminal:
  fontSize: 13
  scrollbackLines: 25000
  copyOnSelect: true
  rightClick: paste
  ligatures: false
  colorScheme:
    name: Dracula
hotkeys:
  new-tab: ['Ctrl-Alt-T']
  split-right:
    - ['Ctrl-K', 'Ctrl-R']
  close-tab: []
  made-up-action: ['Ctrl-9']
  profile:
    some-profile: ['Ctrl-8']
groups:
  - id: g1
    name: Servers
profiles:
  - id: local-1
    type: local
    name: Dev shell
    group: g1
    color: '#ff0000'
    options:
      command: /bin/zsh
      args: ['-l']
      cwd: /srv
      env: { EDITOR: vim }
  - id: ssh-1
    type: ssh
    name: Prod
    group: g1
    options:
      host: prod.test
      port: 2200
      user: deploy
      auth: password
      password: plain-text-secret
      privateKeys: ['file:///keys/id_ed25519', 'file:///keys/second']
      jumpHost: ssh-2
      agentForward: true
      forwardedPorts:
        - { type: Local, host: 127.0.0.1, port: 8080, targetAddress: db, targetPort: 5432, description: db }
      scripts:
        - { expect: 'Password:', send: script-secret }
  - id: telnet-1
    type: telnet
    name: Switch
    options: { host: switch.test, port: 2323 }
  - id: serial-1
    type: serial
    name: Board
    options: { port: /dev/ttyUSB0, baudrate: 115200 }
  - id: docker-1
    type: docker
    name: Container
    options: {}
  - id: broken-ssh
    type: ssh
    name: No host
    options: { user: x }
"##;

fn profile<'a>(config: &'a Config, id: &str) -> &'a ProfileConfig {
    config
        .profiles
        .iter()
        .find(|profile| profile.id == id)
        .unwrap()
}

#[test]
fn imports_local_and_ssh_profiles() {
    let plan = plan_import(FIXTURE, &Config::default()).unwrap();
    let local = profile(&plan.config, "tabby:local-1");
    assert_eq!(local.command, "/bin/zsh");
    assert_eq!(local.args, ["-l"]);
    assert_eq!(local.cwd.as_deref(), Some("/srv"));
    assert_eq!(local.env.get("EDITOR").map(String::as_str), Some("vim"));
    assert_eq!(local.group.as_deref(), Some("tabby:g1"));
    assert_eq!(local.color.as_deref(), Some("#ff0000"));
    let ssh = profile(&plan.config, "tabby:ssh-1").ssh.as_ref().unwrap();
    assert_eq!(
        (ssh.host.as_str(), ssh.port, ssh.user.as_str()),
        ("prod.test", 2200, "deploy")
    );
    assert_eq!(ssh.key_file.as_deref(), Some("/keys/id_ed25519"));
    assert_eq!(
        profile(&plan.config, "tabby:telnet-1")
            .telnet
            .as_ref()
            .unwrap()
            .port,
        2323
    );
    assert_eq!(
        profile(&plan.config, "tabby:serial-1")
            .serial
            .as_ref()
            .unwrap()
            .baud,
        115_200
    );
    assert_eq!(plan.config.groups[0].name, "Servers");
}

#[test]
fn reports_unsupported_options() {
    let report = plan_import(FIXTURE, &Config::default()).unwrap().report;
    let adapted = report.adapted.join("\n");
    for feature in [
        "jump host",
        "port forwarding",
        "login scripts",
        "agent forwarding",
        "extra private keys",
    ] {
        assert!(adapted.contains(feature), "{feature} missing in {adapted}");
    }
    let skipped = report.skipped.join("\n");
    assert!(skipped.contains("Container"), "{skipped}");
    assert!(skipped.contains("No host"), "{skipped}");
    assert!(report.imported.iter().any(|line| line.contains("Prod")));
}

#[test]
fn never_copies_plain_passwords() {
    let plan = plan_import(FIXTURE, &Config::default()).unwrap();
    let saved = toml::to_string(&plan.config).unwrap();
    let report = format!("{:?}", plan.report);
    for secret in ["plain-text-secret", "script-secret"] {
        assert!(!saved.contains(secret), "{secret} reached the config");
        assert!(!report.contains(secret), "{secret} reached the report");
    }
    assert!(
        report.contains("password"),
        "the user must be told the password was not imported"
    );
}

#[test]
fn maps_hotkeys_and_reports_unknown() {
    let plan = plan_import(FIXTURE, &Config::default()).unwrap();
    assert_eq!(plan.config.hotkeys["new-tab"], ["Ctrl-Alt-T"]);
    assert_eq!(plan.config.hotkeys["split-right"], ["Ctrl-K Ctrl-R"]);
    assert!(plan.config.hotkeys["close-tab"].is_empty());
    assert!(!plan.config.hotkeys.contains_key("made-up-action"));
    assert!(
        plan.report
            .skipped
            .iter()
            .any(|line| line.contains("made-up-action"))
    );
}

#[test]
fn maps_appearance_and_terminal() {
    let config = plan_import(FIXTURE, &Config::default()).unwrap().config;
    assert_eq!(config.appearance.tabs_location, TabsLocation::Left);
    assert!(config.appearance.flex_tabs);
    assert_eq!(config.appearance.color_scheme, "Dracula");
    assert!((config.terminal.font_size - 13.0).abs() < f32::EPSILON);
    assert_eq!(config.terminal.scrollback, 25_000);
    assert!(config.terminal.copy_on_select);
    assert_eq!(config.terminal.right_click, RightClick::Paste);
    assert!(!config.terminal.ligatures);
}

#[test]
fn import_is_idempotent() {
    let first = plan_import(FIXTURE, &Config::default()).unwrap().config;
    let second = plan_import(FIXTURE, &first).unwrap().config;
    assert_eq!(first, second);
}

#[test]
fn keeps_existing_user_profiles() {
    let mut existing = Config::default();
    existing.profiles.push(ProfileConfig {
        id: "mine".to_owned(),
        name: "Mine".to_owned(),
        command: "fish".to_owned(),
        ..ProfileConfig::default()
    });
    let plan = plan_import(FIXTURE, &existing).unwrap();
    assert_eq!(profile(&plan.config, "mine").command, "fish");
}

#[test]
fn invalid_yaml_fails() {
    assert!(matches!(
        plan_import("a: [unclosed", &Config::default()),
        Err(ImportError::Config(_))
    ));
    assert!(matches!(
        plan_import("- just\n- a list\n", &Config::default()),
        Err(ImportError::Config(_))
    ));
}

#[test]
fn hostile_values_are_clamped() {
    let config = plan_import(
        "terminal:\n  fontSize: 0.001\n  scrollbackLines: 99999999999\n",
        &Config::default(),
    )
    .unwrap()
    .config;
    assert!((config.terminal.font_size - 6.0).abs() < f32::EPSILON);
    assert!(config.terminal.scrollback <= 200_000);
}
