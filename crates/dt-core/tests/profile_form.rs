//! Creating, editing, duplicating and deleting profiles from the settings form.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_config::{Config, LoginScript, ProfileConfig, SshProfile};
use dt_config::{SessionEnd, SshAuth};
use dt_core::profile_form::{
    FieldId, FormError, ProfileForm, ProfileKind, delete, describe, duplicate, fields, save,
};

fn ssh_form(name: &str) -> ProfileForm {
    let mut form = ProfileForm::new(ProfileKind::Ssh);
    form.set(FieldId::Name, name);
    form.set(FieldId::Host, "example.org");
    form.set(FieldId::User, "admin");
    form
}

#[test]
fn every_kind_starts_with_name_and_group() {
    for kind in [
        ProfileKind::Local,
        ProfileKind::Ssh,
        ProfileKind::Telnet,
        ProfileKind::Serial,
    ] {
        let ids: Vec<FieldId> = fields(kind).iter().map(|field| field.id).collect();
        assert_eq!(&ids[..2], &[FieldId::Name, FieldId::Group], "{kind:?}");
    }
    let ssh: Vec<FieldId> = fields(ProfileKind::Ssh).iter().map(|f| f.id).collect();
    assert_eq!(
        ssh,
        [
            FieldId::Name,
            FieldId::Group,
            FieldId::Host,
            FieldId::Port,
            FieldId::User,
        ]
    );
}

#[test]
fn new_ssh_profile_gets_defaults_and_a_unique_id() {
    let mut config = Config::default();
    let form = ssh_form("Server");
    let first = form.build(&config).unwrap();
    assert_eq!(first.name, "Server");
    let ssh = first.ssh.clone().unwrap();
    assert_eq!(
        (ssh.host.as_str(), ssh.port, ssh.user.as_str()),
        ("example.org", 22, "admin")
    );
    assert!(ssh.private_keys.is_empty());
    save(&mut config, first.clone());
    let second = ssh_form("Server").build(&config).unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(describe(&first), "example.org");
}

#[test]
fn validation_names_the_missing_field() {
    let config = Config::default();
    let mut form = ssh_form("");
    // As Tabby's getSuggestedName: an empty name becomes user@host:port.
    assert_eq!(form.build(&config).unwrap().name, "admin@example.org:22");
    form.set(FieldId::Name, "Server");
    form.set(FieldId::Host, "  ");
    assert_eq!(form.build(&config), Err(FormError::MissingHost));
    form.set(FieldId::Host, "example.org");
    // An empty user is Tabby's "Ask every time".
    form.set(FieldId::User, "");
    assert_eq!(form.build(&config).unwrap().ssh.unwrap().user, "");
    form.set(FieldId::User, "admin");
    for bad in ["0", "65536", "ssh"] {
        form.set(FieldId::Port, bad);
        assert_eq!(form.build(&config), Err(FormError::BadPort), "{bad}");
    }
    let mut serial = ProfileForm::new(ProfileKind::Serial);
    serial.set(FieldId::Name, "Board");
    assert_eq!(serial.build(&config), Err(FormError::MissingSerialPort));
    serial.set(FieldId::SerialPort, "/dev/ttyUSB0");
    serial.set(FieldId::Baud, "fast");
    assert_eq!(serial.build(&config), Err(FormError::BadBaud));
    let mut local = ProfileForm::new(ProfileKind::Local);
    local.set(FieldId::Name, "Shell");
    assert_eq!(local.build(&config), Err(FormError::MissingCommand));
}

#[test]
fn editing_keeps_what_the_form_does_not_show() {
    let mut config = Config::default();
    let original = ProfileConfig {
        id: "tabby:abc".to_owned(),
        name: "Old".to_owned(),
        color: Some("#ff0000".to_owned()),
        ssh: Some(SshProfile {
            host: "old.example".to_owned(),
            port: 2222,
            user: "root".to_owned(),
            private_keys: vec!["~/.ssh/id_ed25519".to_owned()],
            auth: None,
            key_file: None,
            login_scripts: vec![LoginScript {
                expect: "$".to_owned(),
                send: "uptime\n".to_owned(),
                ..LoginScript::default()
            }],
            forwarded_ports: vec![dt_config::ForwardedPort {
                port: 8080,
                target_address: "localhost".to_owned(),
                target_port: 80,
                ..dt_config::ForwardedPort::default()
            }],
            agent_forward: true,
            jump_host: Some("tabby:bastion".to_owned()),
            x11: true,
        }),
        ..ProfileConfig::default()
    };
    save(&mut config, original.clone());
    let mut form = ProfileForm::edit(&original);
    assert_eq!(form.kind(), ProfileKind::Ssh);
    assert_eq!(form.value(FieldId::Port), "2222");
    assert_eq!(form.options().private_keys, ["~/.ssh/id_ed25519"]);
    form.set(FieldId::Name, "New");
    form.options_mut().private_keys.clear();
    let edited = form.build(&config).unwrap();
    save(&mut config, edited);
    assert_eq!(config.profiles.len(), 1);
    let saved = &config.profiles[0];
    assert_eq!(
        (saved.id.as_str(), saved.name.as_str()),
        ("tabby:abc", "New")
    );
    assert_eq!(saved.color.as_deref(), Some("#ff0000"));
    let ssh = saved.ssh.as_ref().unwrap();
    assert!(ssh.private_keys.is_empty());
    assert_eq!(ssh.login_scripts.len(), 1);
    // Editing keeps the forwarded ports and Advanced options it did not touch.
    assert_eq!(ssh.forwarded_ports.len(), 1);
    assert!(ssh.agent_forward);
    assert_eq!(ssh.jump_host.as_deref(), Some("tabby:bastion"));
    assert!(ssh.x11);
}

#[test]
fn changing_the_kind_replaces_the_connection() {
    let config = Config::default();
    let mut form = ssh_form("Router");
    form.set_kind(ProfileKind::Telnet);
    form.set(FieldId::Port, "");
    let profile = form.build(&config).unwrap();
    assert!(profile.ssh.is_none());
    let telnet = profile.telnet.clone().unwrap();
    assert_eq!((telnet.host.as_str(), telnet.port), ("example.org", 23));
    assert_eq!(describe(&profile), "example.org:23");
}

#[test]
fn local_and_serial_profiles_round_trip() {
    let config = Config::default();
    let mut local = ProfileForm::new(ProfileKind::Local);
    local.set(FieldId::Name, "Fish");
    local.set(FieldId::Command, "/usr/bin/fish");
    local.set(FieldId::Args, "-l  --private");
    local.set(FieldId::Cwd, "/tmp");
    let built = local.build(&config).unwrap();
    assert_eq!(built.args, ["-l", "--private"]);
    assert_eq!(built.cwd.as_deref(), Some("/tmp"));
    assert_eq!(
        ProfileForm::edit(&built).value(FieldId::Args),
        "-l --private"
    );
    let mut serial = ProfileForm::new(ProfileKind::Serial);
    serial.set(FieldId::Name, "Board");
    serial.set(FieldId::SerialPort, "/dev/ttyUSB0");
    let board = serial.build(&config).unwrap();
    assert_eq!(board.serial.as_ref().unwrap().baud, 9600);
    assert_eq!(describe(&board), "/dev/ttyUSB0");
}

#[test]
fn duplicate_and_delete() {
    let mut config = Config::default();
    let profile = ssh_form("Server").build(&config).unwrap();
    let id = profile.id.clone();
    save(&mut config, profile);
    let copy = duplicate(&mut config, &id).unwrap();
    assert_eq!(config.profiles.len(), 2);
    assert_ne!(copy, id);
    assert_eq!(config.profiles[1].name, "Server (copy)");
    assert!(delete(&mut config, &id));
    assert!(!delete(&mut config, &id));
    assert_eq!(config.profiles.len(), 1);
    assert_eq!(duplicate(&mut config, "missing"), None);
}

#[test]
fn empty_names_follow_tabby_suggestions() {
    let config = Config::default();
    let mut telnet = ProfileForm::new(ProfileKind::Telnet);
    telnet.set(FieldId::Host, "sw.test");
    assert_eq!(telnet.build(&config).unwrap().name, "sw.test:23");
    let mut serial = ProfileForm::new(ProfileKind::Serial);
    serial.set(FieldId::SerialPort, "/dev/ttyUSB0");
    assert_eq!(serial.build(&config).unwrap().name, "/dev/ttyUSB0");
    let mut local = ProfileForm::new(ProfileKind::Local);
    local.set(FieldId::Command, "/usr/bin/fish");
    assert_eq!(local.build(&config).unwrap().name, "/usr/bin/fish");
}

#[test]
fn copy_of_keeps_settings_with_a_new_id_and_name() {
    let mut config = Config::default();
    let original = ssh_form("Server").build(&config).unwrap();
    save(&mut config, original.clone());
    let form = ProfileForm::copy_of(&original, "Server copy");
    assert!(form.is_new());
    assert_eq!(form.value(FieldId::Name), "Server copy");
    let copy = form.build(&config).unwrap();
    assert_ne!(copy.id, original.id);
    assert_eq!(copy.ssh, original.ssh);
}

#[test]
fn editor_options_round_trip() {
    let config = Config::default();
    let mut form = ssh_form("Server");
    form.options_mut().color = Some("#00ff00".to_owned());
    form.options_mut().icon = Some("fas fa-server".to_owned());
    form.options_mut().disable_dynamic_title = true;
    form.options_mut().session_end = SessionEnd::Close;
    form.options_mut().clear_on_connect = true;
    form.options_mut().auth = Some(SshAuth::PublicKey);
    form.options_mut().private_keys = vec!["~/.ssh/a".to_owned(), "~/.ssh/b".to_owned()];
    let profile = form.build(&config).unwrap();
    assert_eq!(profile.color.as_deref(), Some("#00ff00"));
    assert_eq!(profile.icon.as_deref(), Some("fas fa-server"));
    assert!(profile.disable_dynamic_title && profile.clear_on_connect);
    assert_eq!(profile.behavior_on_session_end, SessionEnd::Close);
    let ssh = profile.ssh.clone().unwrap();
    assert_eq!(ssh.auth, Some(SshAuth::PublicKey));
    assert_eq!(ssh.private_keys, ["~/.ssh/a", "~/.ssh/b"]);
    let again = ProfileForm::edit(&profile);
    assert_eq!(again.options(), form.options());
}

#[test]
fn private_keys_keep_their_order_when_edited() {
    let config = Config::default();
    let mut form = ssh_form("Server");
    form.options_mut().private_keys = vec!["b".to_owned(), "a".to_owned()];
    let profile = form.build(&config).unwrap();
    let mut edit = ProfileForm::edit(&profile);
    edit.options_mut().private_keys.remove(0);
    assert_eq!(
        edit.build(&config).unwrap().ssh.unwrap().private_keys,
        ["a"]
    );
}

#[test]
fn port_addresses() {
    use dt_core::profile_form::{format_address, parse_address};
    assert_eq!(parse_address("8080"), Some((String::new(), 8080)));
    assert_eq!(
        parse_address("0.0.0.0:2222"),
        Some(("0.0.0.0".to_owned(), 2222))
    );
    assert_eq!(parse_address("[::1]:22"), Some(("::1".to_owned(), 22)));
    assert_eq!(parse_address("db:0"), None);
    assert_eq!(parse_address("db:http"), None);
    assert_eq!(format_address("::1", 22), "[::1]:22");
    assert_eq!(format_address("", 80), "80");
}

#[test]
fn serial_stream_modes_round_trip() {
    use dt_config::{SerialInputMode, SerialNewlines, SerialOutputMode};
    let config = Config::default();
    let mut form = ProfileForm::new(ProfileKind::Serial);
    form.set(FieldId::SerialPort, "/dev/ttyUSB0");
    let options = form.options_mut();
    options.serial_input = SerialInputMode::ReadlineHex;
    options.serial_output = SerialOutputMode::Hex;
    options.serial_input_newlines = SerialNewlines::ImplicitCr;
    options.serial_output_newlines = SerialNewlines::CrLf;
    let built = form.build(&config).unwrap();
    let serial = built.serial.as_ref().unwrap();
    assert_eq!(serial.input_mode, SerialInputMode::ReadlineHex);
    assert_eq!(serial.output_newlines, SerialNewlines::CrLf);
    let again = ProfileForm::edit(&built);
    assert_eq!(again.options().serial_output, SerialOutputMode::Hex);
    assert_eq!(
        again.options().serial_input_newlines,
        SerialNewlines::ImplicitCr
    );
}
