//! Shell detection and profiles.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_config::{Config, ProfileConfig};
use dt_core::profiles::{ShellProbe, all_profiles, detect_shells};

fn probe() -> ShellProbe {
    ShellProbe {
        etc_shells: "# comment\n/bin/sh\n/bin/bash\n/usr/bin/bash\n/bin/rbash\n/usr/bin/git-shell\n/usr/bin/zsh\n/sbin/nologin\n/usr/bin/fish\n/gone/ksh\n".to_owned(),
        default_shell: Some("/usr/bin/zsh".to_owned()),
        extra: vec!["/usr/bin/nu".to_owned()],
        exists: Box::new(|path| !path.starts_with("/gone")),
    }
}

#[test]
fn detects_listed_shells_once() {
    let names: Vec<String> = detect_shells(&probe())
        .into_iter()
        .map(|profile| profile.name)
        .collect();
    assert_eq!(names, ["zsh", "sh", "bash", "fish", "nu"]);
}

#[test]
fn default_shell_comes_first_with_stable_id() {
    let shells = detect_shells(&probe());
    assert_eq!(shells[0].id, "local:zsh");
    assert!(shells[0].builtin);
}

#[test]
fn user_profile_overrides_detected() {
    let mut config = Config::default();
    config.profiles.push(ProfileConfig {
        id: "local:zsh".to_owned(),
        name: "My zsh".to_owned(),
        command: "/usr/bin/zsh".to_owned(),
        args: vec!["-l".to_owned()],
        ..ProfileConfig::default()
    });
    config.profiles.push(ProfileConfig {
        id: "custom".to_owned(),
        name: "Htop".to_owned(),
        command: "htop".to_owned(),
        ..ProfileConfig::default()
    });
    let profiles = all_profiles(&config, detect_shells(&probe()));
    assert_eq!(
        profiles
            .iter()
            .filter(|profile| profile.id == "local:zsh")
            .count(),
        1
    );
    let zsh = profiles
        .iter()
        .find(|profile| profile.id == "local:zsh")
        .unwrap();
    assert_eq!(zsh.name, "My zsh");
    assert!(!zsh.builtin);
    assert!(profiles.iter().any(|profile| profile.id == "custom"));
}

#[test]
fn profile_builds_command() {
    let mut config = Config::default();
    let mut user = ProfileConfig {
        id: "dev".to_owned(),
        name: "Dev".to_owned(),
        command: "/bin/bash".to_owned(),
        args: vec!["-l".to_owned()],
        cwd: Some("/srv".to_owned()),
        ..ProfileConfig::default()
    };
    user.env.insert("A".to_owned(), "1".to_owned());
    config.profiles.push(user);
    let profile = all_profiles(&config, Vec::new()).remove(0);
    assert_eq!(profile.command, "/bin/bash");
    assert_eq!(profile.args, ["-l"]);
    assert_eq!(profile.env, [("A".to_owned(), "1".to_owned())]);
    assert_eq!(profile.cwd.as_deref(), Some("/srv"));
}

#[test]
fn environment_values_expand_variables_as_tabby() {
    use dt_core::profiles::substitute_env;
    let lookup = |name: &str| match name {
        "HOME" => Some("/home/dusk".to_owned()),
        "LANG_2" => Some("it".to_owned()),
        _ => None,
    };
    assert_eq!(substitute_env("$HOME/bin", false, lookup), "/home/dusk/bin");
    assert_eq!(substitute_env("x$LANG_2-y", false, lookup), "xit-y");
    assert_eq!(substitute_env("$MISSING:a", false, lookup), ":a");
    assert_eq!(substitute_env("cost $ 5", false, lookup), "cost $ 5");
    assert_eq!(
        substitute_env("%HOME%\\bin", true, lookup),
        "/home/dusk\\bin"
    );
    assert_eq!(substitute_env("50%", true, lookup), "50%");
}

#[test]
fn telnet_and_serial_profiles_keep_their_connection() {
    use dt_config::{Config, LoginScript, ProfileConfig, SerialProfile, TelnetProfile};
    let mut config = Config::default();
    config.profiles.push(ProfileConfig {
        id: "router".to_owned(),
        name: "Router".to_owned(),
        telnet: Some(TelnetProfile {
            host: "10.0.0.1".to_owned(),
            port: 23,
            login_scripts: vec![LoginScript {
                expect: "login:".to_owned(),
                send: "admin".to_owned(),
                ..LoginScript::default()
            }],
        }),
        ..ProfileConfig::default()
    });
    config.profiles.push(ProfileConfig {
        id: "board".to_owned(),
        name: "Board".to_owned(),
        serial: Some(SerialProfile {
            port: "/dev/ttyUSB0".to_owned(),
            baud: 115_200,
            login_scripts: Vec::new(),
        }),
        ..ProfileConfig::default()
    });
    let profiles = dt_core::profiles::all_profiles(&config, Vec::new());
    let router = profiles
        .iter()
        .find(|profile| profile.id == "router")
        .unwrap();
    assert_eq!(router.telnet.as_ref().unwrap().login_scripts.len(), 1);
    let board = profiles
        .iter()
        .find(|profile| profile.id == "board")
        .unwrap();
    assert_eq!(board.serial.as_ref().unwrap().baud, 115_200);
}
