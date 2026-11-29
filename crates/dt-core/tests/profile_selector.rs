//! Profile selector options, quick connect and descriptions, as Tabby's `ProfilesService`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::field_reassign_with_default
)]

use dt_config::{Config, ProfileConfig, ProfileGroup, SerialProfile, SshProfile, TelnetProfile};
use dt_core::profile_selector::{
    TypeColor, base_profile_options, describe, group_path, profile_options, quick_connect_ssh,
    quick_connect_string, quick_connect_telnet, type_color, type_label,
};
use dt_core::profiles::Profile;
use dt_core::selector::SelectorOption;

fn ssh(id: &str, name: &str, user: &str, host: &str, port: u16) -> ProfileConfig {
    ProfileConfig {
        id: id.to_owned(),
        name: name.to_owned(),
        ssh: Some(SshProfile {
            host: host.to_owned(),
            port,
            user: user.to_owned(),
            auth: None,
            private_keys: Vec::new(),
            key_file: None,
            login_scripts: Vec::new(),
            forwarded_ports: Vec::new(),
            ..SshProfile::default()
        }),
        ..ProfileConfig::default()
    }
}

fn shell(name: &str) -> Profile {
    Profile {
        id: format!("local:{name}"),
        name: name.to_owned(),
        command: format!("/bin/{name}"),
        builtin: true,
        ..Profile::default()
    }
}

fn find<'a>(options: &'a [SelectorOption], id: &str) -> &'a SelectorOption {
    options
        .iter()
        .find(|option| option.id == id)
        .unwrap_or_else(|| panic!("{id} missing"))
}

#[test]
fn quick_connect_parses_like_tabby() {
    let full = quick_connect_ssh("deploy@prod.test:2200").unwrap();
    assert_eq!(
        (full.user.as_str(), full.host.as_str(), full.port),
        ("deploy", "prod.test", 2200)
    );
    let plain = quick_connect_ssh("prod.test").unwrap();
    assert_eq!((plain.user.as_str(), plain.port), ("", 22));
    let at = quick_connect_ssh("a@b@host").unwrap();
    assert_eq!((at.user.as_str(), at.host.as_str()), ("a@b", "host"));
    let v6 = quick_connect_ssh("root@[::1]:2222").unwrap();
    assert_eq!((v6.host.as_str(), v6.port), ("::1", 2222));
    assert_eq!(quick_connect_ssh("host:abc"), None);
    assert_eq!(quick_connect_ssh("  "), None);
    assert_eq!(quick_connect_ssh("user@"), None);
    let telnet = quick_connect_telnet("switch.test").unwrap();
    assert_eq!((telnet.host.as_str(), telnet.port), ("switch.test", 23));
    let telnet = quick_connect_telnet("[fe80::1]:2323").unwrap();
    assert_eq!((telnet.host.as_str(), telnet.port), ("fe80::1", 2323));
}

#[test]
fn quick_connect_string_omits_defaults() {
    assert_eq!(
        quick_connect_string(&ssh("a", "A", "root", "h.test", 22)).as_deref(),
        Some("h.test")
    );
    assert_eq!(
        quick_connect_string(&ssh("a", "A", "dusk", "h.test", 2222)).as_deref(),
        Some("dusk@h.test:2222")
    );
    let telnet = ProfileConfig {
        telnet: Some(TelnetProfile {
            host: "sw".to_owned(),
            port: 23,
            login_scripts: Vec::new(),
        }),
        ..ProfileConfig::default()
    };
    assert_eq!(quick_connect_string(&telnet).as_deref(), Some("sw"));
    let local = ProfileConfig {
        command: "/bin/zsh".to_owned(),
        ..ProfileConfig::default()
    };
    assert_eq!(quick_connect_string(&local), None);
}

#[test]
fn descriptions_labels_and_colors_by_kind() {
    let remote = ssh("a", "A", "dusk", "h.test", 2222);
    assert_eq!(describe(&remote), "h.test");
    assert_eq!(type_label(&remote), "SSH");
    assert_eq!(type_color(&remote), TypeColor::Secondary);
    let telnet = ProfileConfig {
        telnet: Some(TelnetProfile {
            host: "sw".to_owned(),
            port: 2323,
            login_scripts: Vec::new(),
        }),
        ..ProfileConfig::default()
    };
    assert_eq!(describe(&telnet), "sw:2323");
    assert_eq!(
        (type_label(&telnet), type_color(&telnet)),
        ("Telnet", TypeColor::Info)
    );
    let serial = ProfileConfig {
        serial: Some(SerialProfile {
            port: "/dev/ttyUSB0".to_owned(),
            baud: 115_200,
            ..SerialProfile::default()
        }),
        ..ProfileConfig::default()
    };
    assert_eq!(describe(&serial), "/dev/ttyUSB0");
    assert_eq!(
        (type_label(&serial), type_color(&serial)),
        ("Serial", TypeColor::Success)
    );
    let local = ProfileConfig {
        command: "/bin/zsh".to_owned(),
        args: vec!["-l".to_owned()],
        ..ProfileConfig::default()
    };
    assert_eq!(describe(&local), "/bin/zsh");
    assert_eq!(
        (type_label(&local), type_color(&local)),
        ("", TypeColor::Warning)
    );
}

fn grouped_config() -> Config {
    let mut config = Config::default();
    config.groups = vec![
        ProfileGroup {
            id: "g1".to_owned(),
            name: "Servers".to_owned(),
            ..ProfileGroup::default()
        },
        ProfileGroup {
            id: "g2".to_owned(),
            name: "Web".to_owned(),
            parent: Some("g1".to_owned()),
            ..ProfileGroup::default()
        },
    ];
    let mut web = ssh("web", "Web 1", "dusk", "web.test", 22);
    web.group = Some("g2".to_owned());
    let mut old = ssh("old", "Old", "dusk", "old.test", 22);
    old.group = Some("Legacy".to_owned());
    let hidden = ssh("hidden", "Hidden", "dusk", "x.test", 22);
    config.profiles = vec![web, old, hidden];
    config.profile_blacklist = vec!["hidden".to_owned(), "local:fish".to_owned()];
    config
}

#[test]
fn group_paths_follow_parents_and_keep_unknown_names() {
    let config = grouped_config();
    assert_eq!(group_path(&config, "g2"), ["Servers", "Web"]);
    assert_eq!(group_path(&config, "Legacy"), ["Legacy"]);
}

#[test]
fn profile_options_match_tabby() {
    let config = grouped_config();
    let builtin = [shell("bash"), shell("fish")];
    let recent = [
        "web".to_owned(),
        "missing".to_owned(),
        "local:bash".to_owned(),
    ];
    let options = profile_options(&config, &builtin, &recent, &[]);

    let web = find(&options, "profile:web");
    assert_eq!(web.group.as_deref(), Some("Servers 🡒 Web"));
    assert_eq!(web.weight, 1);
    assert_eq!(web.description.as_deref(), Some("web.test"));
    assert_eq!(web.free_input_equivalent.as_deref(), Some("dusk@web.test"));
    assert_eq!(
        find(&options, "profile:old").group.as_deref(),
        Some("Legacy")
    );
    let bash = find(&options, "profile:local:bash");
    assert_eq!((bash.group.as_deref(), bash.weight), (Some("Built-in"), 2));
    assert_eq!(bash.icon.as_deref(), Some("fas fa-network-wired"));
    assert!(
        options
            .iter()
            .all(|o| o.id != "profile:hidden" && o.id != "profile:local:fish")
    );

    // Recent: newest first, unknown ids skipped, at most show_recent_profiles.
    let recents: Vec<&SelectorOption> = options
        .iter()
        .filter(|o| o.id.starts_with("recent:"))
        .collect();
    assert_eq!(recents.len(), 2);
    assert_eq!(recents[0].id, "recent:web");
    assert_eq!(recents[0].group.as_deref(), Some("Recent"));
    assert_eq!(recents[0].icon.as_deref(), Some("fas fa-history"));
    assert_eq!((recents[0].weight, recents[1].weight), (-3, -2));
    assert_eq!(find(&options, "clear-recent").weight, -1);
    assert_eq!(find(&options, "clear-recent").name, "Clear recent profiles");

    let manage = find(&options, "manage-profiles");
    assert_eq!(
        (manage.name.as_str(), manage.weight),
        ("Manage profiles", 10)
    );
    let quick_ssh = find(&options, "quick:ssh");
    assert_eq!(quick_ssh.name, "Quick connect");
    assert_eq!(
        quick_ssh.free_input_pattern.as_deref(),
        Some("Connect to \"%s\"...")
    );
    assert_eq!(quick_ssh.description.as_deref(), Some("(SSH)"));
    assert_eq!(quick_ssh.weight, 0);
    let quick_telnet = find(&options, "quick:telnet");
    assert_eq!(
        (quick_telnet.description.as_deref(), quick_telnet.weight),
        (Some("(TELNET)"), 1)
    );
}

#[test]
fn selector_options_follow_the_selector_settings() {
    let mut config = grouped_config();
    config.terminal.show_builtin_profiles = false;
    config.terminal.show_recent_profiles = 0;
    config.default_quick_connect = "telnet".to_owned();
    let options = profile_options(&config, &[shell("bash")], &["web".to_owned()], &[]);
    assert!(
        options
            .iter()
            .all(|o| !o.id.starts_with("recent:") && o.id != "clear-recent")
    );
    assert!(options.iter().all(|o| o.id != "profile:local:bash"));
    assert_eq!(find(&options, "quick:telnet").weight, 0);
    assert_eq!(find(&options, "quick:ssh").weight, 1);
}

#[test]
fn base_profile_options_offer_templates_and_copies() {
    let config = grouped_config();
    let options = base_profile_options(&config, &[shell("bash")], &[]);
    let template = find(&options, "template:ssh");
    assert_eq!(
        (
            template.name.as_str(),
            template.group.as_deref(),
            template.weight
        ),
        ("SSH connection", Some("Template"), 0)
    );
    assert_eq!(find(&options, "template:telnet").name, "Telnet session");
    assert_eq!(find(&options, "template:serial").name, "Serial connection");
    let copy = find(&options, "profile:web");
    assert_eq!(
        (copy.name.as_str(), copy.group.as_deref(), copy.weight),
        ("Web / Web 1", Some("Duplicate an existing profile"), 1)
    );
    assert_eq!(find(&options, "profile:local:bash").name, "bash");
    assert!(options.iter().all(|o| o.id != "profile:hidden"));
}

#[test]
fn disabled_kind_profiles_are_kept_and_marked() {
    let mut config = Config::default();
    config.profiles.push(ProfileConfig {
        id: "board".to_owned(),
        name: "Board".to_owned(),
        serial: Some(SerialProfile::default()),
        ..ProfileConfig::default()
    });
    config
        .profiles
        .push(ssh("web", "Web", "dusk", "web.test", 22));
    let options = profile_options(&config, &[], &[], &["serial", "ssh"]);
    let board = find(&options, "module-off:serial:board");
    assert_eq!(board.name, "Board");
    assert_eq!(board.description.as_deref(), Some("Serial module is off"));
    assert!(options.iter().all(|option| option.id != "profile:board"));
    assert_eq!(
        find(&options, "module-off:ssh:web").description.as_deref(),
        Some("SSH module is off")
    );
    assert!(options.iter().all(|option| option.id != "quick:ssh"));
    find(&options, "quick:telnet");
    let templates = base_profile_options(&config, &[], &["serial"]);
    assert!(
        templates
            .iter()
            .all(|option| option.id != "template:serial")
    );
    find(&templates, "template:ssh");
}
