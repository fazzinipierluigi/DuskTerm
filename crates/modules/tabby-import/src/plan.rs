//! Turns a Tabby configuration into a `DuskTerm` configuration and a report.

use crate::vault::{ImportError, StoredVault};
use dt_config::{
    AgentType, Bell, Config, CursorStyle, ForwardKind, ForwardedPort, LinkModifier, LoginScript,
    ProfileConfig, ProfileGroup, RightClick, SchemeMode, SerialInputMode, SerialNewlines,
    SerialOutputMode, SerialProfile, SessionEnd, SshAuth, SshProfile, TabsLocation, TelnetProfile,
    WindowFrame,
};
use dt_core::commands::action;
use dt_core::hotkeys::parse_sequence;
use dt_core::schemes::find_scheme;
use dt_core::theme::{FOLLOW_SCHEME, builtin_ui_themes};
use serde_json::Value;

const MAX_CONFIG: usize = 16 * 1024 * 1024;

/// What an import did or would do. It never contains secret values.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Report {
    pub imported: Vec<String>,
    /// Values to put in the secret store. They are hidden from `Debug`.
    pub secrets: Vec<crate::env::ImportSecret>,
    pub adapted: Vec<String>,
    pub skipped: Vec<String>,
}

/// The result of planning an import. Nothing has been written yet.
pub struct ImportPlan {
    pub config: Config,
    pub report: Report,
    /// The encrypted Tabby vault, if the configuration has one.
    pub vault: Option<StoredVault>,
    /// The configuration has a vault section that could not be understood.
    pub vault_invalid: bool,
    /// Tabby's trusted server keys, for `DuskTerm`'s `known_hosts`.
    pub known_hosts: Vec<KnownHost>,
}

/// A server key Tabby trusts, as `DuskTerm`'s `known_hosts` stores it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KnownHost {
    pub host: String,
    pub port: u16,
    /// `SHA256:` and the unpadded base64 digest, as OpenSSH prints it.
    pub fingerprint: String,
    /// Tabby's `type`, the key's algorithm such as `ecdsa-sha2-nistp256`; Tabby keeps one key
    /// per host, port and algorithm.
    pub algorithm: Option<String>,
}

/// Tabby's `ssh.knownHosts`: its `digest` is the base64 SHA-256 of the key, with padding.
fn known_hosts(root: &Value, report: &mut Report) -> Vec<KnownHost> {
    let hosts: Vec<KnownHost> = root
        .get("ssh")
        .and_then(|ssh| ssh.get("knownHosts"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let host = text(entry, "host")?.trim();
            let digest = text(entry, "digest")?.trim().trim_end_matches('=');
            let port = entry
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|port| u16::try_from(port).ok())
                .unwrap_or(22);
            let algorithm = text(entry, "type")
                .map(str::trim)
                .filter(|algorithm| !algorithm.is_empty())
                .map(str::to_owned);
            (!host.is_empty() && !digest.is_empty()).then(|| KnownHost {
                host: host.to_owned(),
                port,
                fingerprint: format!("SHA256:{digest}"),
                algorithm,
            })
        })
        .collect();
    if !hosts.is_empty() {
        let noun = if hosts.len() == 1 { "key" } else { "keys" };
        report
            .imported
            .push(format!("{} trusted host {noun}", hosts.len()));
    }
    hosts
}

/// Tabby's `terminal.customColorSchemes`, merged by name with the ones already here.
fn import_custom_schemes(terminal: &Value, config: &mut Config, report: &mut Report) {
    let Some(schemes) = terminal.get("customColorSchemes").and_then(Value::as_array) else {
        return;
    };
    for scheme in schemes {
        let owned = |key: &str| text(scheme, key).unwrap_or_default().to_owned();
        let colors: Vec<String> = scheme
            .get("colors")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let custom = dt_config::CustomColorScheme {
            name: owned("name"),
            foreground: owned("foreground"),
            background: owned("background"),
            cursor: owned("cursor"),
            colors,
        };
        if custom.name.is_empty() || custom.colors.len() < 16 {
            report
                .skipped
                .push(format!("Color scheme {}: incomplete", custom.name));
            continue;
        }
        let list = &mut config.appearance.custom_color_schemes;
        if let Some(own) = list.iter_mut().find(|own| own.name == custom.name) {
            *own = custom;
        } else {
            report
                .imported
                .push(format!("Color scheme {} (custom)", custom.name));
            list.push(custom);
        }
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn owned(value: &Value, key: &str) -> Option<String> {
    text(value, key).map(str::to_owned)
}

/// Tabby's `NewlineMode`; `null` and unknown values keep newlines as they are.
fn newlines(value: &Value, key: &str) -> SerialNewlines {
    match text(value, key) {
        Some("strip") => SerialNewlines::Strip,
        Some("cr") => SerialNewlines::Cr,
        Some("lf") => SerialNewlines::Lf,
        Some("crlf") => SerialNewlines::CrLf,
        Some("implicit_cr") => SerialNewlines::ImplicitCr,
        Some("implicit_lf") => SerialNewlines::ImplicitLf,
        _ => SerialNewlines::Keep,
    }
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn port(value: &Value, key: &str, default: u16) -> u16 {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok())
        .unwrap_or(default)
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

fn key_path(entry: &str) -> String {
    entry.strip_prefix("file://").unwrap_or(entry).to_owned()
}

fn ssh_profile(
    profile_id: &str,
    name: &str,
    options: &Value,
    report: &mut Report,
) -> Option<SshProfile> {
    let host = owned(options, "host")?;
    let keys = strings(options, "privateKeys");
    // A `vault://` entry is not a path, and its key material stays in the Tabby vault.
    let usable: Vec<&String> = keys
        .iter()
        .filter(|key| !key.starts_with("vault://"))
        .collect();
    let mut lost = Vec::new();
    for (present, feature) in [
        (
            text(options, "password").is_some(),
            "saved password (import the vault instead)",
        ),
        (
            keys.len() > usable.len(),
            "private key stored in the Tabby vault",
        ),
        (text(options, "proxyCommand").is_some(), "proxy command"),
        (text(options, "socksProxyHost").is_some(), "SOCKS proxy"),
        (text(options, "httpProxyHost").is_some(), "HTTP proxy"),
    ] {
        if present {
            lost.push(feature);
        }
    }
    if !lost.is_empty() {
        report
            .adapted
            .push(format!("{name}: not imported: {}", lost.join(", ")));
    }
    Some(SshProfile {
        host,
        port: port(options, "port", 22),
        // Tabby omits its default user when saving.
        user: owned(options, "user").unwrap_or_else(|| "root".to_owned()),
        auth: match text(options, "auth") {
            Some("password") => Some(SshAuth::Password),
            Some("publicKey") => Some(SshAuth::PublicKey),
            Some("agent") => Some(SshAuth::Agent),
            Some("keyboardInteractive") => Some(SshAuth::KeyboardInteractive),
            _ => None,
        },
        private_keys: usable.iter().map(|entry| key_path(entry)).collect(),
        key_file: None,
        login_scripts: login_scripts(profile_id, options, report),
        forwarded_ports: forwarded_ports(options),
        agent_forward: flag(options, "agentForward"),
        x11: flag(options, "x11"),
        // Tabby names the jump host by profile id; imported ids carry the `tabby:` prefix.
        jump_host: text(options, "jumpHost").map(|id| format!("tabby:{id}")),
    })
}

/// Tabby's `forwardedPorts`: `type`, `host`, `port`, `targetAddress`, `targetPort`.
fn forwarded_ports(options: &Value) -> Vec<ForwardedPort> {
    options
        .get("forwardedPorts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let kind = match text(entry, "type") {
                Some("Remote") => ForwardKind::Remote,
                Some("Dynamic") => ForwardKind::Dynamic,
                _ => ForwardKind::Local,
            };
            Some(ForwardedPort {
                kind,
                host: owned(entry, "host").unwrap_or_else(|| "127.0.0.1".to_owned()),
                port: u16::try_from(entry.get("port")?.as_u64()?).ok()?,
                target_address: owned(entry, "targetAddress").unwrap_or_default(),
                target_port: entry
                    .get("targetPort")
                    .and_then(Value::as_u64)
                    .and_then(|port| u16::try_from(port).ok())
                    .unwrap_or(0),
                description: owned(entry, "description").unwrap_or_default(),
            })
        })
        .collect()
}

/// Tabby's `scripts`: `expect`, `send`, `isRegex` and `optional`. An answer to a password-like
/// prompt goes to the secret store, and the script keeps a reference.
fn login_scripts(profile_id: &str, options: &Value, report: &mut Report) -> Vec<LoginScript> {
    options
        .get("scripts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, script)| {
            let expect = owned(script, "expect").unwrap_or_default();
            let mut send = owned(script, "send").unwrap_or_default();
            if !send.is_empty() && crate::env::is_secret_prompt(&expect) {
                report
                    .secrets
                    .push(crate::env::ImportSecret::script(profile_id, index, &send));
                send = crate::env::script_reference(profile_id, index);
            }
            LoginScript {
                expect,
                send,
                regex: flag(script, "isRegex"),
                optional: flag(script, "optional"),
            }
        })
        .collect()
}

/// Tabby's `behaviorOnSessionEnd`.
fn session_end(entry: &Value) -> SessionEnd {
    match text(entry, "behaviorOnSessionEnd") {
        Some("keep") => SessionEnd::Keep,
        Some("reconnect") => SessionEnd::Reconnect,
        Some("close") => SessionEnd::Close,
        _ => SessionEnd::Auto,
    }
}

#[allow(clippy::too_many_lines, reason = "one mapping per Tabby profile kind")]
fn convert_profile(entry: &Value, report: &mut Report) -> Option<ProfileConfig> {
    if flag(entry, "isBuiltin") || flag(entry, "isTemplate") {
        return None;
    }
    let kind = text(entry, "type").unwrap_or("unknown");
    let name = text(entry, "name").unwrap_or("Unnamed");
    let options = entry.get("options").unwrap_or(&Value::Null);
    let id = text(entry, "id").map_or_else(
        || format!("tabby:{kind}:{name}"),
        |id| format!("tabby:{id}"),
    );
    let mut profile = ProfileConfig {
        id,
        name: name.to_owned(),
        color: owned(entry, "color"),
        group: text(entry, "group").map(|group| format!("tabby:{group}")),
        disable_dynamic_title: flag(entry, "disableDynamicTitle"),
        behavior_on_session_end: session_end(entry),
        clear_on_connect: flag(entry, "clearServiceMessagesOnConnect"),
        ..ProfileConfig::default()
    };
    let converted = match kind {
        "local" => {
            profile.command = owned(options, "command").unwrap_or_default();
            profile.args = strings(options, "args");
            profile.cwd = owned(options, "cwd");
            // Tabby keeps the environment in its config. Values that look secret go to the
            // secret store instead, and the profile keeps a reference resolved on open.
            if let Some(env) = options.get("env").and_then(Value::as_object) {
                let mut moved = Vec::new();
                // Sorted, so the report does not depend on the JSON map's order.
                let mut entries: Vec<_> = env.iter().collect();
                entries.sort_by(|a, b| a.0.cmp(b.0));
                for (key, value) in entries {
                    let Some(value) = value.as_str() else {
                        continue;
                    };
                    if crate::env::is_secret_name(key) {
                        report
                            .secrets
                            .push(crate::env::ImportSecret::env(&profile.id, key, value));
                        profile
                            .env
                            .insert(key.clone(), crate::env::env_reference(&profile.id, key));
                        moved.push(key.as_str());
                    } else {
                        profile.env.insert(key.clone(), value.to_owned());
                    }
                }
                if !moved.is_empty() {
                    report.adapted.push(format!(
                        "{name}: environment variables kept in the secret store: {}",
                        moved.join(", ")
                    ));
                }
            }
            !profile.command.is_empty()
        }
        "ssh" => {
            profile.ssh = ssh_profile(&profile.id, name, options, report);
            profile.ssh.is_some()
        }
        "telnet" => {
            let scripts = login_scripts(&profile.id, options, report);
            profile.telnet = owned(options, "host").map(|host| TelnetProfile {
                host,
                port: port(options, "port", 23),
                login_scripts: scripts,
            });
            profile.telnet.is_some()
        }
        "serial" => {
            let baud = options
                .get("baudrate")
                .and_then(Value::as_u64)
                .and_then(|baud| u32::try_from(baud).ok());
            let scripts = login_scripts(&profile.id, options, report);
            profile.serial = owned(options, "port").map(|port| SerialProfile {
                port,
                baud: baud.unwrap_or(9600),
                login_scripts: scripts,
                input_mode: match text(options, "inputMode") {
                    Some("local-echo") => SerialInputMode::LocalEcho,
                    Some("readline") => SerialInputMode::Readline,
                    Some("readline-hex") => SerialInputMode::ReadlineHex,
                    _ => SerialInputMode::Normal,
                },
                output_mode: if text(options, "outputMode") == Some("hex") {
                    SerialOutputMode::Hex
                } else {
                    SerialOutputMode::Text
                },
                input_newlines: newlines(options, "inputNewlines"),
                output_newlines: newlines(options, "outputNewlines"),
            });
            profile.serial.is_some()
        }
        other => {
            report
                .skipped
                .push(format!("{name}: profile type {other} is not supported"));
            return None;
        }
    };
    if !converted {
        report
            .skipped
            .push(format!("{name}: required connection details are missing"));
        return None;
    }
    if kind == "local" {
        let mut runs = vec![profile.command.as_str()];
        runs.extend(profile.args.iter().map(String::as_str));
        report
            .imported
            .push(format!("Profile {name} (local): runs {}", runs.join(" ")));
    } else {
        report.imported.push(format!("Profile {name} ({kind})"));
    }
    Some(profile)
}

fn upsert<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T, &T) -> bool) {
    if let Some(existing) = list.iter_mut().find(|existing| same(existing, &item)) {
        *existing = item;
    } else {
        list.push(item);
    }
}

/// Fills what `value` lacks from `defaults`, recursively; `value` wins.
fn fill_missing(value: &mut Value, defaults: &Value) {
    if let (Some(target), Some(source)) = (value.as_object_mut(), defaults.as_object()) {
        for (key, default) in source {
            match target.get_mut(key) {
                Some(existing) => fill_missing(existing, default),
                None => {
                    target.insert(key.clone(), default.clone());
                }
            }
        }
    }
}

/// A profile with Tabby's `profileDefaults` for its type applied, as Tabby applies them.
fn with_profile_defaults(root: &Value, entry: &Value) -> Value {
    let mut merged = entry.clone();
    if let Some(defaults) = text(entry, "type")
        .and_then(|kind| root.get("profileDefaults").and_then(|all| all.get(kind)))
    {
        fill_missing(&mut merged, defaults);
    }
    merged
}

fn import_profiles(root: &Value, config: &mut Config, report: &mut Report) {
    for hidden in strings(root, "profileBlacklist") {
        let id = format!("tabby:{hidden}");
        if !config.profile_blacklist.contains(&id) {
            config.profile_blacklist.push(id);
        }
    }
    if let Some(kind) = text(root, "defaultQuickConnectProvider") {
        kind.clone_into(&mut config.default_quick_connect);
    }
    for group in root
        .get("groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(id) = text(group, "id") {
            let name = text(group, "name").unwrap_or(id).to_owned();
            let item = ProfileGroup {
                id: format!("tabby:{id}"),
                name,
                parent: text(group, "parentGroupId").map(|parent| format!("tabby:{parent}")),
                icon: owned(group, "icon"),
                color: owned(group, "color"),
            };
            upsert(&mut config.groups, item, |a, b| a.id == b.id);
        }
    }
    for entry in root
        .get("profiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let merged = with_profile_defaults(root, entry);
        if let Some(profile) = convert_profile(&merged, report) {
            upsert(&mut config.profiles, profile, |a, b| a.id == b.id);
        }
    }
}

fn chord_text(entry: &Value) -> Option<String> {
    match entry {
        Value::String(text) => Some(text.clone()),
        Value::Array(parts) => {
            let parts: Option<Vec<&str>> = parts.iter().map(Value::as_str).collect();
            parts.map(|parts| parts.join(" "))
        }
        _ => None,
    }
}

fn import_hotkeys(root: &Value, config: &mut Config, report: &mut Report) {
    let Some(hotkeys) = root.get("hotkeys").and_then(Value::as_object) else {
        return;
    };
    for (id, value) in hotkeys {
        let entries = match value {
            Value::String(_) => std::slice::from_ref(value),
            Value::Array(list) => list.as_slice(),
            _ => {
                report.skipped.push(format!(
                    "Hotkeys for {id}: per-profile hotkeys are not supported"
                ));
                continue;
            }
        };
        if action(id).is_none() {
            report
                .skipped
                .push(format!("Hotkey {id}: no matching action"));
            continue;
        }
        let keys: Vec<String> = entries.iter().filter_map(chord_text).collect();
        if keys.len() != entries.len() || keys.iter().any(|key| parse_sequence(key).is_none()) {
            report
                .skipped
                .push(format!("Hotkey {id}: keys could not be read"));
            continue;
        }
        config.hotkeys.insert(id.clone(), keys);
        report.imported.push(format!("Hotkey {id}"));
    }
}

fn set_flag(section: &Value, key: &str, target: &mut bool) {
    if let Some(value) = section.get(key).and_then(Value::as_bool) {
        *target = value;
    }
}

/// Tabby's `ssh` settings.
fn import_ssh_settings(root: &Value, config: &mut Config) {
    let Some(ssh) = root.get("ssh") else {
        return;
    };
    set_flag(ssh, "warnOnClose", &mut config.ssh.warn_on_close);
    set_flag(ssh, "verifyHostKeys", &mut config.ssh.verify_host_keys);
    match ssh.get("agentType").and_then(Value::as_str) {
        Some("auto") => config.ssh.agent_type = AgentType::Auto,
        Some("pageant") => config.ssh.agent_type = AgentType::Pageant,
        Some("pipe") => config.ssh.agent_type = AgentType::Pipe,
        _ => {}
    }
    // Tabby's `null` and an empty path both mean OpenSSH's default pipe.
    if ssh.get("agentPath").is_some() {
        config.ssh.agent_path = owned(ssh, "agentPath");
    }
}

/// Tabby's top-level `language`, `enableWelcomeTab` and `recoverTabs`.
fn import_general(root: &Value, config: &mut Config) {
    if let Some(language) = owned(root, "language") {
        config.general.language = Some(language);
    }
    set_flag(
        root,
        "enableWelcomeTab",
        &mut config.general.enable_welcome_tab,
    );
    set_flag(root, "recoverTabs", &mut config.general.recover_tabs);
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "font sizes are small and clamped afterwards"
)]
fn import_settings(root: &Value, config: &mut Config, report: &mut Report) {
    import_general(root, config);
    let empty = Value::Null;
    let appearance = root.get("appearance").unwrap_or(&empty);
    match text(appearance, "tabsLocation") {
        Some("top") => config.appearance.tabs_location = TabsLocation::Top,
        Some("bottom") => config.appearance.tabs_location = TabsLocation::Bottom,
        Some("left") => config.appearance.tabs_location = TabsLocation::Left,
        Some("right") => config.appearance.tabs_location = TabsLocation::Right,
        _ => {}
    }
    set_flag(appearance, "flexTabs", &mut config.appearance.flex_tabs);
    set_flag(appearance, "cycleTabs", &mut config.appearance.cycle_tabs);
    set_flag(
        appearance,
        "lastTabClosesWindow",
        &mut config.appearance.last_tab_closes_window,
    );
    let terminal = root.get("terminal").unwrap_or(&empty);
    if let Some(font) = terminal.get("font").and_then(Value::as_str) {
        config.terminal.font_family = terminal_font(font);
    }
    if let Some(size) = terminal.get("fontSize").and_then(Value::as_f64) {
        config.terminal.font_size = size as f32;
    }
    if let Some(padding) = terminal.get("linePadding").and_then(Value::as_f64) {
        config.terminal.line_padding = padding as f32;
    }
    if let Some(lines) = terminal.get("scrollbackLines").and_then(Value::as_u64) {
        config.terminal.scrollback = usize::try_from(lines).unwrap_or(usize::MAX);
    }
    set_flag(terminal, "ligatures", &mut config.terminal.ligatures);
    if let Some(count) = terminal.get("showRecentProfiles").and_then(Value::as_u64) {
        config.terminal.show_recent_profiles = usize::try_from(count).unwrap_or(usize::MAX);
    }
    set_flag(
        terminal,
        "showBuiltinProfiles",
        &mut config.terminal.show_builtin_profiles,
    );
    if let Some(profile) = text(terminal, "profile") {
        // Tabby's built-in ids (`local:...`) match DuskTerm's detected shells; others are imported.
        config.terminal.default_profile = Some(if profile.contains(':') {
            profile.to_owned()
        } else {
            format!("tabby:{profile}")
        });
    }
    set_flag(
        terminal,
        "copyOnSelect",
        &mut config.terminal.copy_on_select,
    );
    set_flag(
        terminal,
        "pasteOnMiddleClick",
        &mut config.terminal.paste_on_middle_click,
    );
    set_flag(
        terminal,
        "warnOnMultilinePaste",
        &mut config.terminal.warn_on_multiline_paste,
    );
    set_flag(
        terminal,
        "scrollOnInput",
        &mut config.terminal.scroll_on_input,
    );
    match text(terminal, "rightClick") {
        Some("paste") => config.terminal.right_click = RightClick::Paste,
        Some("menu") => config.terminal.right_click = RightClick::Menu,
        Some("off") => config.terminal.right_click = RightClick::Off,
        _ => {}
    }
    if let Some(separator) = owned(terminal, "wordSeparator") {
        config.terminal.word_separator = separator;
    }
    import_custom_schemes(terminal, config, report);
    for (key, target) in [
        ("colorScheme", &mut config.appearance.color_scheme),
        (
            "lightColorScheme",
            &mut config.appearance.light_color_scheme,
        ),
    ] {
        if let Some(name) = terminal.get(key).and_then(|scheme| text(scheme, "name")) {
            let custom = config
                .appearance
                .custom_color_schemes
                .iter()
                .any(|scheme| scheme.name == name);
            if custom || find_scheme(name).is_some() {
                name.clone_into(target);
            } else {
                report.adapted.push(format!(
                    "Color scheme {name} is not bundled, the current one stays"
                ));
            }
        }
    }
    import_window_settings(root, appearance, terminal, config, report);
    config.sanitize();
}

/// Tabby's `appearance.theme`: "Follow the color scheme" or a `DuskTerm` built-in theme is kept;
/// a theme from a Tabby plugin has no counterpart and falls back to following the scheme.
fn import_ui_theme(appearance: &Value, config: &mut Config, report: &mut Report) {
    let Some(name) = text(appearance, "theme") else {
        return;
    };
    let known = name == FOLLOW_SCHEME || builtin_ui_themes().iter().any(|t| t.name == name);
    if known {
        name.clone_into(&mut config.appearance.theme);
    } else {
        FOLLOW_SCHEME.clone_into(&mut config.appearance.theme);
        report.skipped.push(format!(
            "Theme {name}: plugin themes are not supported, the theme follows the color scheme"
        ));
    }
}

/// Window, Appearance and Color scheme pages: frame, tab bar, cursor, fonts and palette.
/// Tabby's `clickableLinks.modifier`.
fn import_link_modifier(root: &Value, config: &mut Config) {
    let modifier = root
        .get("clickableLinks")
        .and_then(|links| links.get("modifier"))
        .and_then(Value::as_str);
    config.terminal.link_modifier = match modifier {
        Some("ctrlKey") => LinkModifier::Ctrl,
        Some("altKey") => LinkModifier::Alt,
        Some("shiftKey") => LinkModifier::Shift,
        Some("metaKey") => LinkModifier::Meta,
        _ => config.terminal.link_modifier,
    };
}

/// Tabby's docking: side, always on top, and the two size fractions.
#[allow(
    clippy::cast_possible_truncation,
    reason = "fractions of the screen, clamped afterwards"
)]
fn import_docking(appearance: &Value, config: &mut Config) {
    match text(appearance, "dock") {
        Some("off") => config.appearance.dock = dt_config::Dock::Off,
        Some("top") => config.appearance.dock = dt_config::Dock::Top,
        Some("left") => config.appearance.dock = dt_config::Dock::Left,
        Some("right") => config.appearance.dock = dt_config::Dock::Right,
        Some("bottom") => config.appearance.dock = dt_config::Dock::Bottom,
        _ => {}
    }
    set_flag(
        appearance,
        "dockAlwaysOnTop",
        &mut config.appearance.dock_always_on_top,
    );
    if let Some(fill) = appearance.get("dockFill").and_then(Value::as_f64) {
        config.appearance.dock_fill = (fill as f32).clamp(0.05, 1.0);
    }
    if let Some(space) = appearance.get("dockSpace").and_then(Value::as_f64) {
        config.appearance.dock_space = (space as f32).clamp(0.2, 1.0);
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "values are small and clamped afterwards"
)]
fn import_window_settings(
    root: &Value,
    appearance: &Value,
    terminal: &Value,
    config: &mut Config,
    report: &mut Report,
) {
    import_ui_theme(appearance, config, report);
    if let Some(accessibility) = root.get("accessibility") {
        set_flag(
            accessibility,
            "animations",
            &mut config.appearance.animations,
        );
    }
    match text(appearance, "frame") {
        Some("native") => config.appearance.frame = WindowFrame::Native,
        Some("thin") => config.appearance.frame = WindowFrame::Thin,
        Some("full") => config.appearance.frame = WindowFrame::Full,
        _ => {}
    }
    match text(appearance, "colorSchemeMode") {
        Some("auto") => config.appearance.color_scheme_mode = SchemeMode::Auto,
        Some("dark") => config.appearance.color_scheme_mode = SchemeMode::Dark,
        Some("light") => config.appearance.color_scheme_mode = SchemeMode::Light,
        _ => {}
    }
    if let Some(spaciness) = appearance.get("spaciness").and_then(Value::as_f64) {
        config.appearance.spaciness = spaciness as f32;
        // Tabby insets the terminal by max(0, 30 px × spaciness − 15 px).
        config.terminal.padding = (30.0 * spaciness as f32 - 15.0).max(0.0);
    }
    import_docking(appearance, config);
    set_flag(
        appearance,
        "tabsInFullscreen",
        &mut config.appearance.tabs_in_fullscreen,
    );
    match text(terminal, "cursor") {
        Some("block") => config.terminal.cursor = CursorStyle::Block,
        Some("beam") => config.terminal.cursor = CursorStyle::Beam,
        Some("underline") => config.terminal.cursor = CursorStyle::Underline,
        _ => {}
    }
    for (key, target) in [
        ("fontWeight", &mut config.terminal.font_weight),
        ("fontWeightBold", &mut config.terminal.font_weight_bold),
    ] {
        if let Some(weight) = terminal.get(key).and_then(Value::as_f64) {
            *target = weight.clamp(0.0, f64::from(u16::MAX)) as u16;
        }
    }
    if let Some(ratio) = terminal.get("minimumContrastRatio").and_then(Value::as_f64) {
        config.terminal.minimum_contrast_ratio = ratio as f32;
    }
    if let Some(step) = terminal.get("paneResizeStep").and_then(Value::as_f64) {
        config.terminal.pane_resize_step = step as f32;
    }
    if let Some(font) = owned(terminal, "fallbackFont") {
        config.terminal.fallback_font = Some(font).filter(|font| !font.trim().is_empty());
    }
    for (key, target) in [
        ("cursorBlink", &mut config.terminal.cursor_blink),
        (
            "showTabProfileIcon",
            &mut config.terminal.show_tab_profile_icon,
        ),
        ("hideCloseButton", &mut config.terminal.hide_close_button),
        (
            "hideTabOptionsButton",
            &mut config.terminal.hide_tab_options_button,
        ),
        ("hideTabIndex", &mut config.terminal.hide_tab_index),
        (
            "focusFollowsMouse",
            &mut config.terminal.focus_follows_mouse,
        ),
        ("paletteGenerate", &mut config.terminal.palette_generate),
        ("paletteHarmonious", &mut config.terminal.palette_harmonious),
        (
            "drawBoldTextInBrightColors",
            &mut config.terminal.bold_is_bright,
        ),
        ("bracketedPaste", &mut config.terminal.bracketed_paste),
        (
            "replaceNewlinesWithSpacesOnPaste",
            &mut config.terminal.replace_line_breaks_on_paste,
        ),
        (
            "trimWhitespaceOnPaste",
            &mut config.terminal.trim_whitespace_on_paste,
        ),
        ("bellFlashFrame", &mut config.terminal.bell_flash_frame),
        ("autoOpen", &mut config.terminal.auto_open),
    ] {
        set_flag(terminal, key, target);
    }
    import_link_modifier(root, config);
    import_ssh_settings(root, config);
    // Tabby's audible bell has no sound here; a desktop notification takes its place.
    match terminal.get("bell").and_then(Value::as_str) {
        Some("off") => config.terminal.bell = Bell::Off,
        Some("visual") => config.terminal.bell = Bell::Visual,
        Some("audible") => config.terminal.bell = Bell::Notify,
        _ => {}
    }
}

/// Plans an import on top of `existing`. Nothing is written.
///
/// # Errors
/// Returns [`ImportError::Config`] if the text is not a valid Tabby configuration.
pub fn plan_import(yaml: &str, existing: &Config) -> Result<ImportPlan, ImportError> {
    if yaml.len() > MAX_CONFIG {
        return Err(ImportError::Config("the file is too large".to_owned()));
    }
    let root: Value =
        serde_norway::from_str(yaml).map_err(|error| ImportError::Config(error.to_string()))?;
    if !root.is_object() {
        return Err(ImportError::Config(
            "expected a mapping at the top level".to_owned(),
        ));
    }
    let mut config = existing.clone();
    let mut report = Report::default();
    import_profiles(&root, &mut config, &mut report);
    import_hotkeys(&root, &mut config, &mut report);
    import_settings(&root, &mut config, &mut report);
    let section = root.get("vault").filter(|vault| !vault.is_null());
    let vault = section.and_then(|vault| serde_json::from_value::<StoredVault>(vault.clone()).ok());
    let vault_invalid = section.is_some() && vault.is_none();
    let known_hosts = known_hosts(&root, &mut report);
    if vault_invalid {
        report
            .skipped
            .push("Vault: its format was not recognized".to_owned());
    }
    Ok(ImportPlan {
        config,
        report,
        vault,
        vault_invalid,
        known_hosts,
    })
}

/// Tabby's `terminal.font` is a CSS family list. Its first family becomes the terminal font;
/// `JetBrains Mono Nerd Font` in any variant is the font `DuskTerm` embeds.
fn terminal_font(css: &str) -> Option<String> {
    let first = css
        .split(',')
        .next()?
        .trim()
        .trim_matches(|c| c == '"' || c == '\'');
    let compact: String = first
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    if first.is_empty() || compact == "monospace" || compact.starts_with("jetbrainsmononerdfont") {
        None
    } else {
        Some(first.to_owned())
    }
}
