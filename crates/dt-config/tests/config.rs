//! Configuration persistence.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_config::{
    CURRENT_VERSION, Config, ConfigStore, LoadStatus, LocalState, ProfileGroup, SessionEnd,
    TabsLocation,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn dir() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("dt-config-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn defaults_round_trip() {
    let path = dir();
    let (mut store, report) = ConfigStore::open(&path).unwrap();
    assert_eq!(report.config, LoadStatus::Missing);
    assert_eq!(store.config().version, CURRENT_VERSION);
    store.config_mut().appearance.tabs_location = TabsLocation::Left;
    store.config_mut().terminal.font_size = 15.0;
    store.save().unwrap();
    let (again, report) = ConfigStore::open(&path).unwrap();
    assert_eq!(report.config, LoadStatus::Loaded);
    assert_eq!(again.config(), store.config());
}

#[test]
fn missing_fields_use_defaults() {
    let path = dir();
    fs::write(
        path.join("config.toml"),
        "version = 1\n[terminal]\nfont_size = 18.0\n",
    )
    .unwrap();
    let (store, _) = ConfigStore::open(&path).unwrap();
    assert!((store.config().terminal.font_size - 18.0).abs() < f32::EPSILON);
    assert_eq!(
        store.config().terminal.scrollback,
        Config::default().terminal.scrollback
    );
}

#[test]
fn unknown_fields_survive_save() {
    let path = dir();
    fs::write(
        path.join("config.toml"),
        "version = 1\nfuture_key = 7\n[terminal]\nfuture_option = \"x\"\n",
    )
    .unwrap();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    store.config_mut().terminal.font_size = 13.0;
    store.save().unwrap();
    let text = fs::read_to_string(path.join("config.toml")).unwrap();
    assert!(text.contains("future_key = 7"), "{text}");
    assert!(text.contains("future_option"), "{text}");
    assert!(text.contains("font_size = 13"), "{text}");
}

#[test]
fn migrates_old_version() {
    let path = dir();
    fs::write(path.join("config.toml"), "[terminal]\nfont_size = 11.0\n").unwrap();
    let (store, report) = ConfigStore::open(&path).unwrap();
    assert_eq!(report.config, LoadStatus::Migrated { from: 0 });
    assert_eq!(store.config().version, CURRENT_VERSION);
    assert!(
        fs::read_dir(&path)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().contains(".v0.bak"))
    );
}

#[test]
fn newer_version_is_read_only() {
    let path = dir();
    let text = format!(
        "version = {}\n[terminal]\nfont_size = 22.0\n",
        CURRENT_VERSION + 1
    );
    fs::write(path.join("config.toml"), &text).unwrap();
    let (mut store, report) = ConfigStore::open(&path).unwrap();
    assert!(matches!(report.config, LoadStatus::NewerVersion { .. }));
    assert!(store.save().is_err());
    assert_eq!(fs::read_to_string(path.join("config.toml")).unwrap(), text);
}

#[test]
fn corrupt_file_keeps_defaults_and_text() {
    let path = dir();
    let text = "version = 1\n[terminal\nbroken";
    fs::write(path.join("config.toml"), text).unwrap();
    let (mut store, report) = ConfigStore::open(&path).unwrap();
    assert!(matches!(report.config, LoadStatus::Invalid { .. }));
    assert_eq!(store.config(), &Config::default());
    assert!(store.save().is_err());
    assert_eq!(fs::read_to_string(path.join("config.toml")).unwrap(), text);
}

#[test]
fn reload_keeps_last_valid_config() {
    let path = dir();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    store.config_mut().terminal.font_size = 17.0;
    store.save().unwrap();
    fs::write(path.join("config.toml"), "not = [valid").unwrap();
    assert!(store.reload().is_err());
    assert!((store.config().terminal.font_size - 17.0).abs() < f32::EPSILON);
    fs::write(
        path.join("config.toml"),
        "version = 1\n[terminal]\nfont_size = 19.0\n",
    )
    .unwrap();
    store.reload().unwrap();
    assert!((store.config().terminal.font_size - 19.0).abs() < f32::EPSILON);
    store.save().unwrap();
}

#[test]
fn save_is_atomic() {
    let path = dir();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    store.save().unwrap();
    let leftovers: Vec<_> = fs::read_dir(&path)
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn local_state_is_separate() {
    let path = dir();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    *store.local_mut() = LocalState {
        window_width: Some(900.0),
        window_height: Some(700.0),
        maximized: true,
        recent_profiles: vec!["p1".to_owned()],
        collapsed_groups: Vec::new(),
    };
    store.save().unwrap();
    let config = fs::read_to_string(path.join("config.toml")).unwrap();
    let local = fs::read_to_string(path.join("local.toml")).unwrap();
    assert!(!config.contains("window_width"));
    assert!(local.contains("window_width"));
    let (again, _) = ConfigStore::open(&path).unwrap();
    assert!(again.local().maximized);
}

#[test]
fn unreadable_reload_blocks_save() {
    let path = dir();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    store.save().unwrap();
    let bytes = b"version = 1\n# caf\xe8\n".to_vec();
    fs::write(path.join("config.toml"), &bytes).unwrap();
    assert!(store.reload().is_err());
    assert!(store.save().is_err());
    assert_eq!(fs::read(path.join("config.toml")).unwrap(), bytes);
}

#[test]
fn save_keeps_comments_and_unknown_profile_keys() {
    let path = dir();
    let text = "# my settings\nversion = 1\n\n[terminal]\n# big font\nfont_size = 18.0\n\n[[profiles]]\nid = \"dev\"\nname = \"Dev\"\ncommand = \"bash\"\nfuture = 1\n";
    fs::write(path.join("config.toml"), text).unwrap();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    store.config_mut().appearance.flex_tabs = true;
    store.config_mut().profiles[0].name = "Work".to_owned();
    store.save().unwrap();
    let saved = fs::read_to_string(path.join("config.toml")).unwrap();
    for wanted in [
        "# my settings",
        "# big font",
        "future = 1",
        "name = \"Work\"",
        "flex_tabs = true",
    ] {
        assert!(saved.contains(wanted), "{wanted} missing in:\n{saved}");
    }
}

#[test]
fn removed_entries_stay_removed() {
    let path = dir();
    let text = "version = 1\n[hotkeys]\nnew-tab = [\"Ctrl-N\"]\n\n[[profiles]]\nid = \"a\"\nname = \"A\"\ncommand = \"sh\"\n";
    fs::write(path.join("config.toml"), text).unwrap();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    store.config_mut().hotkeys.clear();
    store.config_mut().profiles.clear();
    store.save().unwrap();
    let (again, _) = ConfigStore::open(&path).unwrap();
    assert!(again.config().hotkeys.is_empty());
    assert!(again.config().profiles.is_empty());
}

#[test]
fn out_of_range_values_are_clamped() {
    let path = dir();
    fs::write(
        path.join("config.toml"),
        "version = 1\n[terminal]\nfont_size = 0.001\nscrollback = 0\n",
    )
    .unwrap();
    let (store, _) = ConfigStore::open(&path).unwrap();
    assert!((store.config().terminal.font_size - 6.0).abs() < f32::EPSILON);
    assert!(store.config().terminal.scrollback >= 100);
    fs::write(
        path.join("config.toml"),
        "version = 1\n[terminal]\nfont_size = nan\n",
    )
    .unwrap();
    let (store, _) = ConfigStore::open(&path).unwrap();
    assert!(
        (store.config().terminal.font_size - Config::default().terminal.font_size).abs()
            < f32::EPSILON
    );
}

#[test]
fn tabby_window_and_appearance_defaults() {
    let config = Config::default();
    assert_eq!(config.appearance.frame, dt_config::WindowFrame::Thin);
    assert_eq!(
        config.appearance.color_scheme_mode,
        dt_config::SchemeMode::Dark
    );
    assert!(!config.appearance.tabs_in_fullscreen);
    assert!(config.appearance.animations);
    assert_eq!(config.terminal.font_weight, 400);
    assert_eq!(config.terminal.font_weight_bold, 700);
    assert!((config.terminal.minimum_contrast_ratio - 4.0).abs() < f32::EPSILON);
    assert!(!config.terminal.show_tab_profile_icon);
    assert!(!config.terminal.hide_close_button);
    assert!(!config.terminal.hide_tab_options_button);
    assert!(!config.terminal.palette_generate);
}

#[test]
fn tabby_ranges_are_enforced() {
    let path = dir();
    fs::write(
        path.join("config.toml"),
        "version = 1\n[appearance]\nspaciness = 3.0\nframe = \"native\"\n[terminal]\nfont_weight = 1234\nfont_weight_bold = 449\nminimum_contrast_ratio = 0.0\n",
    )
    .unwrap();
    let (store, _) = ConfigStore::open(&path).unwrap();
    let config = store.config();
    assert!((config.appearance.spaciness - 1.4).abs() < f32::EPSILON);
    assert_eq!(config.appearance.frame, dt_config::WindowFrame::Native);
    assert_eq!(config.terminal.font_weight, 900);
    assert_eq!(config.terminal.font_weight_bold, 400);
    assert!((config.terminal.minimum_contrast_ratio - 1.0).abs() < f32::EPSILON);
}

#[test]
fn save_keeps_comments_in_entries_without_id() {
    let path = dir();
    let text = "version = 1\n\n# my snippets\n[[module_settings.quick-cmds.commands]]\n# deploy, careful\nname = \"Deploy\"\ntext = \"make\" # inline note\n";
    fs::write(path.join("config.toml"), text).unwrap();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    store
        .config_mut()
        .modules
        .insert("quick-cmds".to_owned(), false);
    store.save().unwrap();
    let saved = fs::read_to_string(path.join("config.toml")).unwrap();
    for wanted in ["# my snippets", "# deploy, careful", "# inline note"] {
        assert!(saved.contains(wanted), "{wanted} missing in:\n{saved}");
    }
}

#[test]
fn terminal_text_defaults_match_tabby() {
    let terminal = Config::default().terminal;
    assert!((terminal.font_size - 14.0).abs() < f32::EPSILON);
    assert!(!terminal.ligatures);
    assert!(terminal.line_padding.abs() < f32::EPSILON);
}

#[test]
fn padding_is_clamped_and_defaults() {
    // Tabby's terminal margin at spaciness 1: max(0, 30 px × 1 − 15 px).
    assert!((Config::default().terminal.padding - 15.0).abs() < f32::EPSILON);
    let path = dir();
    for (text, want) in [("80.0", 40.0), ("-2.0", 0.0), ("nan", 15.0), ("6.5", 6.5)] {
        fs::write(
            path.join("config.toml"),
            format!("version = 1\n[terminal]\npadding = {text}\n"),
        )
        .unwrap();
        let (store, _) = ConfigStore::open(&path).unwrap();
        assert!(
            (store.config().terminal.padding - want).abs() < f32::EPSILON,
            "{text}"
        );
    }
    // Older configs without the key take the default.
    fs::write(
        path.join("config.toml"),
        "version = 1\n[terminal]\nfont_size = 13.0\n",
    )
    .unwrap();
    let (store, _) = ConfigStore::open(&path).unwrap();
    assert!((store.config().terminal.padding - 15.0).abs() < f32::EPSILON);
}

#[test]
fn line_padding_is_bounded() {
    let path = dir();
    for (text, want) in [("40.0", 20.0), ("-2.0", 0.0), ("nan", 0.0), ("2.5", 2.5)] {
        fs::write(
            path.join("config.toml"),
            format!("version = 1\n[terminal]\nline_padding = {text}\n"),
        )
        .unwrap();
        let (store, _) = ConfigStore::open(&path).unwrap();
        assert!(
            (store.config().terminal.line_padding - want).abs() < f32::EPSILON,
            "{text}"
        );
    }
}

#[test]
fn tabby_profile_defaults() {
    let config = Config::default();
    assert!(config.groups.is_empty());
    assert!(config.profile_blacklist.is_empty());
    assert_eq!(config.default_quick_connect, "ssh");
    assert_eq!(config.terminal.default_profile, None);
    assert_eq!(config.terminal.show_recent_profiles, 3);
    assert!(config.terminal.show_builtin_profiles);
    let profile = dt_config::ProfileConfig::default();
    assert!(!profile.disable_dynamic_title);
    assert_eq!(profile.behavior_on_session_end, SessionEnd::Auto);
    assert!(!profile.clear_on_connect);
    let state = LocalState::default();
    assert!(state.recent_profiles.is_empty() && state.collapsed_groups.is_empty());
}

#[test]
fn key_file_becomes_first_private_key() {
    let path = dir();
    fs::write(
        path.join("config.toml"),
        "version = 1\n[[profiles]]\nid = \"a\"\nname = \"A\"\n[profiles.ssh]\nhost = \"h\"\nuser = \"u\"\nkey_file = \"~/.ssh/a\"\n",
    )
    .unwrap();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    let ssh = store.config().profiles[0].ssh.clone().unwrap();
    assert_eq!(ssh.private_keys, ["~/.ssh/a"]);
    assert_eq!(ssh.auth, None);
    store.config_mut().terminal.font_size = 15.0;
    store.save().unwrap();
    let text = fs::read_to_string(path.join("config.toml")).unwrap();
    assert!(!text.contains("key_file"), "{text}");
    assert!(text.contains("private_keys = [\"~/.ssh/a\"]"), "{text}");
}

#[test]
fn groups_round_trip() {
    let path = dir();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    let group = ProfileGroup {
        id: "g2".to_owned(),
        name: "Child".to_owned(),
        parent: Some("g1".to_owned()),
        icon: Some("fas fa-folder".to_owned()),
        color: Some("#00ff00".to_owned()),
    };
    store.config_mut().groups.push(group.clone());
    store.config_mut().profile_blacklist.push("p1".to_owned());
    store.config_mut().terminal.default_profile = Some("p2".to_owned());
    store.save().unwrap();
    let (reopened, _) = ConfigStore::open(&path).unwrap();
    assert_eq!(reopened.config().groups, [group]);
    assert_eq!(reopened.config().profile_blacklist, ["p1"]);
    assert_eq!(
        reopened.config().terminal.default_profile.as_deref(),
        Some("p2")
    );
}

fn ssh_profile(id: &str, name: &str) -> dt_config::ProfileConfig {
    dt_config::ProfileConfig {
        id: id.to_owned(),
        name: name.to_owned(),
        ssh: Some(dt_config::SshProfile {
            host: "127.0.0.1".to_owned(),
            port: 2222,
            user: "dusk".to_owned(),
            auth: None,
            private_keys: Vec::new(),
            key_file: None,
            login_scripts: Vec::new(),
            forwarded_ports: Vec::new(),
            ..dt_config::SshProfile::default()
        }),
        ..dt_config::ProfileConfig::default()
    }
}

#[test]
fn saving_copies_of_ssh_profiles_keeps_valid_toml() {
    let path = dir();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    store.config_mut().profiles.push(ssh_profile("a", "A"));
    store.save().unwrap();
    store.config_mut().profiles.push(ssh_profile("b", "A copy"));
    store.save().unwrap();
    store.config_mut().profile_blacklist.push("b".to_owned());
    store.save().unwrap();
    let text = fs::read_to_string(path.join("config.toml")).unwrap();
    let (reopened, report) = ConfigStore::open(&path).unwrap();
    assert_eq!(report.config, LoadStatus::Loaded, "{text}");
    assert_eq!(reopened.config().profiles.len(), 2, "{text}");
}

#[test]
fn replacing_profiles_keeps_valid_toml() {
    let path = dir();
    let (mut store, _) = ConfigStore::open(&path).unwrap();
    // The app reloads the file after each save, as its watcher does.
    let check = |store: &mut ConfigStore, step: &str| {
        let text = fs::read_to_string(store.path()).unwrap();
        let parsed: Result<toml::Table, _> = text.parse();
        assert!(parsed.is_ok(), "{step}:\n{text}");
        store.reload().unwrap();
    };
    store
        .config_mut()
        .profiles
        .push(ssh_profile("lab", "lab server"));
    store.save().unwrap();
    check(&mut store, "create");
    store.local_mut().recent_profiles.push("lab".to_owned());
    store.save().unwrap();
    store.config_mut().profiles[0].name = "lab box".to_owned();
    store.save().unwrap();
    check(&mut store, "rename");
    store.config_mut().profiles.clear();
    store.save().unwrap();
    check(&mut store, "delete");
    store
        .config_mut()
        .profiles
        .push(ssh_profile("t", "dusk@127.0.0.1:2222"));
    store.save().unwrap();
    check(&mut store, "template");
    store
        .config_mut()
        .profiles
        .push(ssh_profile("t-copy", "dusk@127.0.0.1:2222 copy"));
    store.save().unwrap();
    check(&mut store, "copy");
    store
        .config_mut()
        .profile_blacklist
        .push("t-copy".to_owned());
    store.save().unwrap();
    check(&mut store, "hide");
}

#[test]
fn config_text_check_reports_syntax_errors() {
    assert!(dt_config::check_config_text("version = 1\n[terminal]\nfont_size = 12.0\n").is_ok());
    assert!(dt_config::check_config_text("version = = 1").is_err());
    assert!(dt_config::check_config_text(&dt_config::default_config_text()).is_ok());
}

#[test]
fn serial_stream_modes_use_tabby_values() {
    use dt_config::{SerialInputMode, SerialNewlines, SerialOutputMode, SerialProfile};
    let profile: SerialProfile = toml::from_str(
        "port = \"/dev/ttyS0\"\ninput_mode = \"readline-hex\"\noutput_mode = \"hex\"\ninput_newlines = \"implicit_cr\"\noutput_newlines = \"crlf\"\n",
    )
    .unwrap();
    assert_eq!(profile.input_mode, SerialInputMode::ReadlineHex);
    assert_eq!(profile.output_mode, SerialOutputMode::Hex);
    assert_eq!(profile.input_newlines, SerialNewlines::ImplicitCr);
    assert_eq!(profile.output_newlines, SerialNewlines::CrLf);
    let plain: SerialProfile = toml::from_str("port = \"/dev/ttyS0\"\n").unwrap();
    assert_eq!(
        plain,
        SerialProfile {
            port: "/dev/ttyS0".to_owned(),
            ..SerialProfile::default()
        }
    );
    let text = toml::to_string(&plain).unwrap();
    assert!(
        !text.contains("input_mode"),
        "defaults are not written: {text}"
    );
}

#[test]
fn follow_scheme_saved_by_the_old_default_becomes_dusk_term_once() {
    // Version 1 wrote the old default, "Follow the color scheme", into every saved config.
    let path = dir();
    fs::write(
        path.join("config.toml"),
        "version = 1\n[appearance]\ntheme = \"Follow the color scheme\"\nopacity = 0.9\n",
    )
    .unwrap();
    let (store, report) = ConfigStore::open(&path).unwrap();
    assert_eq!(report.config, LoadStatus::Migrated { from: 1 });
    assert_eq!(store.config().appearance.theme, "Dusk Term");
    let text = fs::read_to_string(path.join("config.toml")).unwrap();
    assert!(text.contains("theme = \"Dusk Term\""), "{text}");
    assert!(text.contains("version = 2"), "{text}");
    // Another theme saved by version 1 is kept.
    let path = dir();
    fs::write(
        path.join("config.toml"),
        "version = 1\n[appearance]\ntheme = \"Charcoal\"\n",
    )
    .unwrap();
    let (store, _) = ConfigStore::open(&path).unwrap();
    assert_eq!(store.config().appearance.theme, "Charcoal");
}

#[test]
fn follow_scheme_chosen_again_stays() {
    let path = dir();
    fs::write(
        path.join("config.toml"),
        format!("version = {CURRENT_VERSION}\n[appearance]\ntheme = \"Follow the color scheme\"\n"),
    )
    .unwrap();
    let (store, report) = ConfigStore::open(&path).unwrap();
    assert_eq!(report.config, LoadStatus::Loaded);
    assert_eq!(store.config().appearance.theme, "Follow the color scheme");
}

#[test]
fn the_pane_header_bar_shows_only_when_split_by_default() {
    assert_eq!(
        Config::default().terminal.pane_header,
        dt_config::PaneHeader::Split
    );
    let path = dir();
    fs::write(
        path.join("config.toml"),
        "version = 1\n[terminal]\npane_header = \"always\"\n",
    )
    .unwrap();
    let (store, _) = ConfigStore::open(&path).unwrap();
    assert_eq!(
        store.config().terminal.pane_header,
        dt_config::PaneHeader::Always
    );
    fs::write(
        path.join("config.toml"),
        "version = 1\n[terminal]\npane_header = \"never\"\n",
    )
    .unwrap();
    let (store, _) = ConfigStore::open(&path).unwrap();
    assert_eq!(
        store.config().terminal.pane_header,
        dt_config::PaneHeader::Never
    );
}
