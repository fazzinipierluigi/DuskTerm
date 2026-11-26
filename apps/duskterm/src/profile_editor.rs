//! The profile editor, as Tabby's `editProfileModal`: the profile name as header, a left column
//! with Name, Group, Icon, Color and the session options, a right column with the kind's tabs,
//! and Save and Cancel. Options `DuskTerm` does not support yet are shown disabled.
//!
//! The keyboard moves through every control as a browser form does: Tab and Shift+Tab, Space or
//! Enter to activate, Left and Right to change a choice.

use crate::color_picker::{ColorPicker, ColorPickerEvent, format_hex, parse_hex};
use crate::icons;
use crate::settings_ui::{NOT_SUPPORTED, radio_button, radio_group, select_button, toggle};
use crate::text_field::{TextField, TextFieldEvent};
use dt_config::ForwardKind;
use dt_config::{
    Config, LoginScript, ProfileConfig, SerialInputMode, SerialNewlines, SerialOutputMode,
    SessionEnd, SshAuth,
};
use dt_core::i18n::tr;
use dt_core::profile_form::{
    FieldId, FormError, ProfileForm, ProfileKind, fields, format_address, parse_address,
};
use dt_core::selector::SelectorOption;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Hsla, KeyDownEvent,
    MouseButton, Render, SharedString, Subscription, Window, div, font, prelude::*, px, rgb, svg,
};

/// Where a password is saved: the SSH user, host and port.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PasswordTarget {
    pub user: String,
    pub host: String,
    pub port: u16,
}

pub(crate) enum ProfileEditorEvent {
    Saved(Box<ProfileConfig>),
    Cancelled,
    SetPassword(PasswordTarget),
    ForgetPassword(PasswordTarget),
    /// The focused control changed; the settings page writes its test dump.
    Focused,
    /// Open the dropdown of a field; the settings page shows it over the editor.
    Pick(EditorPick),
}

/// A field chosen from a dropdown with search, as Tabby's typeahead inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EditorPick {
    Group,
    Icon,
    /// Tabby's Connection: Direct or through a jump host.
    Connection,
    JumpHost,
}

/// Tabby's connection modes; only Direct and Jump host are supported.
const CONNECTION_MODES: [(&str, &str, Option<&str>); 5] = [
    ("direct", "Direct", None),
    (
        "proxy-command",
        "Proxy command",
        Some("Command's stdin/stdout is used instead of a network connection"),
    ),
    (
        "jump",
        "Jump host",
        Some("Connect to a different host first and use it as a proxy"),
    ),
    (
        "socks",
        "SOCKS proxy",
        Some("Connect through a proxy server"),
    ),
    ("http", "HTTP proxy", Some("Using CONNECT method")),
];

/// The free-text choice of a dropdown.
const NEW_GROUP: &str = "\u{0}free";

const SESSION_END: [(SessionEnd, &str); 4] = [
    (SessionEnd::Auto, "Auto"),
    (SessionEnd::Keep, "Keep"),
    (SessionEnd::Reconnect, "Reconnect"),
    (SessionEnd::Close, "Close"),
];
const AUTH: [(Option<SshAuth>, &str, &str, bool); 5] = [
    (None, "Auto", icons::RUN, true),
    (Some(SshAuth::Password), "Password", icons::KEYBOARD, true),
    (Some(SshAuth::PublicKey), "Key", icons::KEY, true),
    (Some(SshAuth::Agent), "Agent", icons::KEY, true),
    (
        Some(SshAuth::KeyboardInteractive),
        "Interactive",
        icons::KEYBOARD,
        true,
    ),
];

/// Tabby's input modes, with their descriptions.
const SERIAL_INPUT: [(SerialInputMode, &str, &str); 4] = [
    (
        SerialInputMode::Normal,
        "Normal",
        "Input is sent as you type",
    ),
    (
        SerialInputMode::LocalEcho,
        "Local echo",
        "Immediately echoes your input locally",
    ),
    (
        SerialInputMode::Readline,
        "Line by line",
        "Line editor, input is sent after you press Enter",
    ),
    (
        SerialInputMode::ReadlineHex,
        "Hexadecimal",
        "Send bytes by typing in hex values",
    ),
];
const SERIAL_OUTPUT: [(SerialOutputMode, &str, &str); 2] = [
    (
        SerialOutputMode::Text,
        "Normal",
        "Output is shown as it is received",
    ),
    (
        SerialOutputMode::Hex,
        "Hexadecimal",
        "Output is shown as a hexdump",
    ),
];
/// Tabby's newline modes.
const SERIAL_NEWLINES: [(SerialNewlines, &str); 7] = [
    (SerialNewlines::Keep, "Keep"),
    (SerialNewlines::Strip, "Strip"),
    (SerialNewlines::Cr, "Force CR"),
    (SerialNewlines::Lf, "Force LF"),
    (SerialNewlines::CrLf, "Force CRLF"),
    (SerialNewlines::ImplicitCr, "Implicit CR in every LF"),
    (SerialNewlines::ImplicitLf, "Implicit LF in every CR"),
];

/// The next choice of a cycling list, by `step`.
fn next_choice<T: Copy + PartialEq>(choices: &[T], current: T, step: i32) -> T {
    let index = choices.iter().position(|c| *c == current).unwrap_or(0);
    choices
        .get(cycle(index, choices.len(), step))
        .copied()
        .unwrap_or(current)
}

/// One stop of the focus ring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Control {
    Text(FieldId),
    Icon,
    Color,
    Group,
    DynamicTitle,
    SessionEnd,
    ClearOnConnect,
    AgentForward,
    X11,
    Connection,
    JumpHost,
    SerialInput,
    SerialInputNewlines,
    SerialOutput,
    SerialOutputNewlines,
    Tab(usize),
    Auth,
    SetPassword,
    Forget,
    RemoveKey(usize),
    AddKey,
    ScriptExpect(usize),
    ScriptSend(usize),
    ScriptRegex(usize),
    ScriptOptional(usize),
    RemoveScript(usize),
    AddScript,
    PortKind(usize),
    PortBind(usize),
    PortTarget(usize),
    PortDescription(usize),
    RemovePort(usize),
    AddPort,
    Save,
    Cancel,
}

impl Control {
    fn label(self) -> String {
        match self {
            Self::Text(id) => format!("{id:?}"),
            Self::Icon => "Icon".to_owned(),
            Self::Color => "Color".to_owned(),
            Self::Group => "Group".to_owned(),
            Self::DynamicTitle => "Disable dynamic tab title".to_owned(),
            Self::SessionEnd => "When a session ends".to_owned(),
            Self::ClearOnConnect => "Clear terminal after connection".to_owned(),
            Self::AgentForward => "Agent forwarding".to_owned(),
            Self::X11 => "X11 forwarding".to_owned(),
            Self::Connection => "Connection".to_owned(),
            Self::JumpHost => "Jump host".to_owned(),
            Self::SerialInput => "Input mode".to_owned(),
            Self::SerialInputNewlines => "Input newlines".to_owned(),
            Self::SerialOutput => "Output mode".to_owned(),
            Self::SerialOutputNewlines => "Output newlines".to_owned(),
            Self::Tab(index) => format!("tab:{index}"),
            Self::Auth => "Authentication method".to_owned(),
            Self::SetPassword => "Set password".to_owned(),
            Self::Forget => "Forget".to_owned(),
            Self::RemoveKey(index) => format!("remove-key:{index}"),
            Self::AddKey => "Add a private key".to_owned(),
            Self::ScriptExpect(index) => format!("expect:{index}"),
            Self::ScriptSend(index) => format!("send:{index}"),
            Self::ScriptRegex(index) => format!("regex:{index}"),
            Self::ScriptOptional(index) => format!("optional:{index}"),
            Self::RemoveScript(index) => format!("remove-script:{index}"),
            Self::AddScript => "Add".to_owned(),
            Self::PortKind(index) => format!("port-kind:{index}"),
            Self::PortBind(index) => format!("port-bind:{index}"),
            Self::PortTarget(index) => format!("port-target:{index}"),
            Self::PortDescription(index) => format!("port-description:{index}"),
            Self::RemovePort(index) => format!("remove-port:{index}"),
            Self::AddPort => "Add port".to_owned(),
            Self::Save => "Save".to_owned(),
            Self::Cancel => "Cancel".to_owned(),
        }
    }
}

/// The kind's tabs, as Tabby's settings components name them.
fn tabs(kind: ProfileKind) -> &'static [&'static str] {
    match kind {
        ProfileKind::Ssh => &[
            "General",
            "Ports",
            "Advanced",
            "Ciphers",
            "Colors",
            "Login scripts",
            "Input",
        ],
        ProfileKind::Telnet | ProfileKind::Serial => &["General", "Login scripts", "Input"],
        ProfileKind::Local => &["General"],
    }
}

/// Tabby's titles on the tabs `DuskTerm` does not support yet.
fn unsupported_items(kind: ProfileKind, tab: &str) -> &'static [&'static str] {
    match tab {
        // Serial shows its input and output modes on the General page, as Tabby.
        "Input" if kind == ProfileKind::Serial => &["Backspace key mode"],
        "Ports" => &["Port forwarding"],
        "Advanced" => &[
            "Skip MoTD/banner",
            "Reuse session for multiple tabs",
            "Remember current directory",
            "Terminal type",
            "Keep Alive Interval (Milliseconds)",
            "Max Keep Alive Count",
            "Ready Timeout (Milliseconds)",
        ],
        "Ciphers" => &["Ciphers", "Key exchange", "Host key"],
        "Colors" => &["Color scheme"],
        "Input" => &["Backspace key mode", "Input mode", "Output mode"],
        _ => &[],
    }
}

fn cycle(current: usize, count: usize, step: i32) -> usize {
    let count = count.max(1);
    if step < 0 {
        (current + count - 1) % count
    } else {
        (current + 1) % count
    }
}

pub(crate) struct ProfileEditor {
    form: ProfileForm,
    /// Tabby's Connection set to Jump host, kept while no host is chosen yet.
    jump_mode: bool,
    config: Config,
    inputs: Vec<(FieldId, Entity<TextField>)>,
    icon: Entity<TextField>,
    color: Entity<TextField>,
    scripts: Vec<(Entity<TextField>, Entity<TextField>)>,
    /// Ports page: listen address, target address and description of each forwarded port.
    ports: Vec<[Entity<TextField>; 3]>,
    tab: usize,
    ring: usize,
    focus: FocusHandle,
    error: Option<FormError>,
    theme: Theme,
    subscriptions: Vec<Subscription>,
    /// The color picker under the Color field, while open.
    picker: Option<(Entity<ColorPicker>, Subscription)>,
}

impl EventEmitter<ProfileEditorEvent> for ProfileEditor {}

impl ProfileEditor {
    pub(crate) fn new(
        form: ProfileForm,
        config: Config,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let icon_text = form.options().icon.clone().unwrap_or_default();
        let color_text = form.options().color.clone().unwrap_or_default();
        let icon = cx.new(|cx| TextField::new(&icon_text, "fas fa-terminal", theme, cx));
        let color = cx.new(|cx| TextField::new(&color_text, "#000000", theme, cx));
        let jump_mode = form.options().jump_host.is_some();
        let mut editor = Self {
            form,
            jump_mode,
            config,
            inputs: Vec::new(),
            icon,
            color,
            scripts: Vec::new(),
            ports: Vec::new(),
            tab: 0,
            ring: 0,
            focus: cx.focus_handle(),
            error: None,
            theme,
            subscriptions: Vec::new(),
            picker: None,
        };
        editor.build_inputs(window, cx);
        editor.focus_current(window, cx);
        editor
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The focused control's label, for the real-key flows.
    pub(crate) fn focused_label(&self) -> String {
        self.controls()
            .get(self.ring)
            .map_or_else(String::new, |control| control.label())
    }

    fn build_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.subscriptions.clear();
        let theme = self.theme;
        self.inputs = fields(self.form.kind())
            .iter()
            .filter(|spec| spec.id != FieldId::Group)
            .map(|spec| {
                let value = self.form.value(spec.id).to_owned();
                let input = cx.new(|cx| TextField::new(&value, spec.placeholder, theme, cx));
                (spec.id, input)
            })
            .collect();
        self.scripts = self
            .form
            .options()
            .login_scripts
            .iter()
            .map(|script| {
                let expect = cx.new(|cx| TextField::new(&script.expect, tr("Expect"), theme, cx));
                let send = cx.new(|cx| TextField::new(&script.send, tr("Send"), theme, cx));
                (expect, send)
            })
            .collect();
        self.ports = self
            .form
            .options()
            .forwarded_ports
            .iter()
            .map(|port| {
                let bind = if port.port == 0 {
                    String::new()
                } else {
                    format_address(&port.host, port.port)
                };
                let target = if port.target_port == 0 {
                    String::new()
                } else {
                    format_address(&port.target_address, port.target_port)
                };
                [
                    cx.new(|cx| TextField::new(&bind, "127.0.0.1:8080", theme, cx)),
                    cx.new(|cx| TextField::new(&target, "host:port", theme, cx)),
                    cx.new(|cx| TextField::new(&port.description, tr("Description"), theme, cx)),
                ]
            })
            .collect();
        let mut text_fields: Vec<Entity<TextField>> =
            self.inputs.iter().map(|(_, input)| input.clone()).collect();
        for fields in &self.ports {
            text_fields.extend(fields.iter().cloned());
        }
        text_fields.push(self.icon.clone());
        text_fields.push(self.color.clone());
        for (expect, send) in &self.scripts {
            text_fields.push(expect.clone());
            text_fields.push(send.clone());
        }
        for input in text_fields {
            let subscription = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                this.on_text_event(event, window, cx);
            });
            self.subscriptions.push(subscription);
        }
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        for (id, input) in &self.inputs {
            self.form.set(*id, input.read(cx).text());
        }
        let text = |field: &Entity<TextField>| {
            let value = field.read(cx).text().trim().to_owned();
            (!value.is_empty()).then_some(value)
        };
        let (icon, color) = (text(&self.icon), text(&self.color));
        let scripts: Vec<LoginScript> = self
            .scripts
            .iter()
            .zip(self.form.options().login_scripts.clone())
            .map(|((expect, send), script)| LoginScript {
                expect: expect.read(cx).text().to_owned(),
                send: send.read(cx).text().to_owned(),
                ..script
            })
            .collect();
        let ports: Vec<dt_config::ForwardedPort> = self
            .ports
            .iter()
            .zip(self.form.options().forwarded_ports.clone())
            .map(|([bind, target, description], mut port)| {
                if let Some((host, number)) = parse_address(bind.read(cx).text()) {
                    port.host = if host.is_empty() {
                        "127.0.0.1".to_owned()
                    } else {
                        host
                    };
                    port.port = number;
                }
                if let Some((host, number)) = parse_address(target.read(cx).text()) {
                    port.target_address = host;
                    port.target_port = number;
                }
                description
                    .read(cx)
                    .text()
                    .trim()
                    .clone_into(&mut port.description);
                port
            })
            .collect();
        let options = self.form.options_mut();
        options.icon = icon;
        options.color = color;
        options.login_scripts = scripts;
        options.forwarded_ports = ports;
    }

    fn connectable(&self) -> bool {
        self.form.kind() != ProfileKind::Local
    }

    fn password_shown(&self) -> bool {
        self.form.kind() == ProfileKind::Ssh
            && !self.form.value(FieldId::User).trim().is_empty()
            && matches!(self.form.options().auth, None | Some(SshAuth::Password))
    }

    fn keys_shown(&self) -> bool {
        self.form.kind() == ProfileKind::Ssh
            && matches!(self.form.options().auth, None | Some(SshAuth::PublicKey))
    }

    fn tab_title(&self) -> &'static str {
        tabs(self.form.kind())
            .get(self.tab)
            .copied()
            .unwrap_or("General")
    }

    /// The focus ring, in visual order.
    fn controls(&self) -> Vec<Control> {
        let mut ring = vec![
            Control::Text(FieldId::Name),
            Control::Group,
            Control::Icon,
            Control::Color,
            Control::DynamicTitle,
            Control::SessionEnd,
        ];
        if self.connectable() {
            ring.push(Control::ClearOnConnect);
        }
        ring.extend((0..tabs(self.form.kind()).len()).map(Control::Tab));
        match self.tab_title() {
            "General" => {
                if self.form.kind() == ProfileKind::Ssh {
                    ring.push(Control::Connection);
                    if self.jump_mode {
                        ring.push(Control::JumpHost);
                    }
                }
                for (id, _) in &self.inputs {
                    if *id != FieldId::Name {
                        ring.push(Control::Text(*id));
                    }
                }
                if self.form.kind() == ProfileKind::Serial {
                    ring.extend([
                        Control::SerialInput,
                        Control::SerialInputNewlines,
                        Control::SerialOutput,
                        Control::SerialOutputNewlines,
                    ]);
                }
                if self.form.kind() == ProfileKind::Ssh {
                    ring.push(Control::Auth);
                    if self.password_shown() {
                        ring.push(Control::SetPassword);
                        ring.push(Control::Forget);
                    }
                    if self.keys_shown() {
                        let keys = self.form.options().private_keys.len();
                        ring.extend((0..keys).map(Control::RemoveKey));
                        ring.push(Control::AddKey);
                    }
                }
            }
            "Login scripts" => {
                for index in 0..self.scripts.len() {
                    ring.extend([
                        Control::ScriptExpect(index),
                        Control::ScriptSend(index),
                        Control::ScriptRegex(index),
                        Control::ScriptOptional(index),
                        Control::RemoveScript(index),
                    ]);
                }
                ring.push(Control::AddScript);
            }
            "Ports" => {
                for index in 0..self.ports.len() {
                    ring.extend([
                        Control::PortKind(index),
                        Control::PortBind(index),
                        Control::PortTarget(index),
                        Control::PortDescription(index),
                        Control::RemovePort(index),
                    ]);
                }
                ring.push(Control::AddPort);
            }
            "Advanced" if self.form.kind() == ProfileKind::Ssh => {
                ring.extend([Control::X11, Control::AgentForward]);
            }
            _ => {}
        }
        ring.extend([Control::Save, Control::Cancel]);
        ring
    }

    fn text_entity(&self, control: Control) -> Option<Entity<TextField>> {
        match control {
            Control::Text(id) => self
                .inputs
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, e)| e.clone()),
            Control::Color => Some(self.color.clone()),
            Control::ScriptExpect(index) => self.scripts.get(index).map(|(e, _)| e.clone()),
            Control::ScriptSend(index) => self.scripts.get(index).map(|(_, s)| s.clone()),
            Control::PortBind(index) => self.ports.get(index).map(|fields| fields[0].clone()),
            Control::PortTarget(index) => self.ports.get(index).map(|fields| fields[1].clone()),
            Control::PortDescription(index) => {
                self.ports.get(index).map(|fields| fields[2].clone())
            }
            _ => None,
        }
    }

    fn focus_current(&self, window: &mut Window, cx: &mut Context<Self>) {
        let control = self.controls().get(self.ring).copied();
        match control.and_then(|c| self.text_entity(c)) {
            Some(input) => window.focus(&input.read(cx).focus_handle()),
            None => window.focus(&self.focus),
        }
        cx.emit(ProfileEditorEvent::Focused);
    }

    fn move_ring(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        let count = self.controls().len().max(1);
        self.ring = if back {
            (self.ring + count - 1) % count
        } else {
            (self.ring + 1) % count
        };
        self.focus_current(window, cx);
        cx.notify();
    }

    fn on_text_event(
        &mut self,
        event: &TextFieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextFieldEvent::Changed => {
                self.error = None;
                self.sync(cx);
                cx.notify();
            }
            TextFieldEvent::Submit => self.save(window, cx),
            TextFieldEvent::Cancel => cx.emit(ProfileEditorEvent::Cancelled),
            TextFieldEvent::Next { back } => self.move_ring(*back, window, cx),
        }
    }

    fn target(&self) -> PasswordTarget {
        PasswordTarget {
            user: self.form.value(FieldId::User).trim().to_owned(),
            host: self.form.value(FieldId::Host).trim().to_owned(),
            port: self.form.value(FieldId::Port).trim().parse().unwrap_or(22),
        }
    }

    fn groups(&self) -> Vec<String> {
        self.config
            .groups
            .iter()
            .map(|group| group.name.clone())
            .collect()
    }

    /// Tabby's jump host label: "group / name".
    fn profile_label(&self, profile: &ProfileConfig) -> String {
        let group = profile.group.as_deref().and_then(|id| {
            self.config
                .groups
                .iter()
                .find(|g| g.id == id || g.name == id)
        });
        match group {
            Some(group) => format!("{} / {}", group.name, profile.name),
            None => profile.name.clone(),
        }
    }

    /// The chosen jump host, or Tabby's "Select".
    fn jump_host_label(&self) -> String {
        self.form
            .options()
            .jump_host
            .as_deref()
            .and_then(|id| self.config.profiles.iter().find(|p| p.id == id))
            .map_or_else(
                || tr("Select").to_owned(),
                |profile| self.profile_label(profile),
            )
    }

    /// The Icon dropdown's label: the catalog name, the stored name, or Default.
    fn icon_label(&self) -> String {
        let icon = self.form.options().icon.clone().unwrap_or_default();
        if icon.is_empty() {
            return tr("Default").to_owned();
        }
        icons::PROFILE_ICONS
            .iter()
            .find(|(name, ..)| *name == icon)
            .map_or(icon.clone(), |(_, label, _)| (*label).to_owned())
    }

    /// The choices of a dropdown, with the current one first.
    pub(crate) fn pick_options(&self, pick: EditorPick) -> Vec<SelectorOption> {
        match pick {
            EditorPick::Group => {
                let current = self.form.value(FieldId::Group).to_owned();
                let mut options = vec![SelectorOption {
                    id: String::new(),
                    name: tr("Ungrouped").to_owned(),
                    icon: Some("fas fa-folder".to_owned()),
                    weight: i32::from(!current.is_empty()),
                    ..SelectorOption::default()
                }];
                let mut groups = self.groups();
                groups.sort_by_key(|name| name.to_lowercase());
                groups.dedup();
                options.extend(groups.into_iter().map(|name| SelectorOption {
                    weight: if name == current { 0 } else { 2 },
                    id: name.clone(),
                    name,
                    icon: Some("fas fa-folder".to_owned()),
                    ..SelectorOption::default()
                }));
                options.push(SelectorOption {
                    id: NEW_GROUP.to_owned(),
                    free_input_pattern: Some(tr("Create a new group: %s").to_owned()),
                    weight: 10,
                    ..SelectorOption::default()
                });
                options
            }
            EditorPick::Connection => CONNECTION_MODES
                .iter()
                .enumerate()
                .map(|(index, (id, name, description))| {
                    let supported = matches!(*id, "direct" | "jump");
                    SelectorOption {
                        id: (*id).to_owned(),
                        name: tr(name).to_owned(),
                        description: if supported {
                            description.map(|text| tr(text).to_owned())
                        } else {
                            Some(tr(NOT_SUPPORTED).to_owned())
                        },
                        weight: i32::try_from(index).unwrap_or_default(),
                        ..SelectorOption::default()
                    }
                })
                .collect(),
            EditorPick::JumpHost => {
                // Tabby's list: every other SSH profile, as "group / name".
                let own = self.form.original_id();
                let mut options: Vec<SelectorOption> = self
                    .config
                    .profiles
                    .iter()
                    .filter(|profile| profile.ssh.is_some() && profile.id != own)
                    .map(|profile| SelectorOption {
                        id: profile.id.clone(),
                        name: self.profile_label(profile),
                        icon: Some("fas fa-server".to_owned()),
                        description: profile.ssh.as_ref().map(|ssh| ssh.host.clone()),
                        ..SelectorOption::default()
                    })
                    .collect();
                options.sort_by_key(|option| option.name.to_lowercase());
                options
            }
            EditorPick::Icon => {
                let current = self.form.options().icon.clone().unwrap_or_default();
                let mut options = vec![SelectorOption {
                    id: String::new(),
                    name: tr("Default").to_owned(),
                    weight: i32::from(!current.is_empty()),
                    ..SelectorOption::default()
                }];
                options.extend(icons::PROFILE_ICONS.iter().map(|(name, label, _)| {
                    SelectorOption {
                        id: (*name).to_owned(),
                        name: (*label).to_owned(),
                        description: Some((*name).to_owned()),
                        icon: Some((*name).to_owned()),
                        weight: if *name == current { 0 } else { 2 },
                        ..SelectorOption::default()
                    }
                }));
                // Tabby accepts any Font Awesome name; unknown ones show the terminal icon.
                options.push(SelectorOption {
                    id: NEW_GROUP.to_owned(),
                    free_input_pattern: Some(tr("Use \"%s\"").to_owned()),
                    weight: 10,
                    ..SelectorOption::default()
                });
                options
            }
        }
    }

    /// Gives the keyboard back to the editor after a dropdown closes.
    pub(crate) fn refocus(&self, window: &mut Window) {
        window.focus(&self.focus);
    }

    /// Applies a dropdown choice. `query` is the typed text, for the free option.
    pub(crate) fn apply_pick(
        &mut self,
        pick: EditorPick,
        id: &str,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = if id == NEW_GROUP { query.trim() } else { id };
        match pick {
            EditorPick::Connection => match id {
                "direct" => {
                    self.jump_mode = false;
                    self.form.options_mut().jump_host = None;
                }
                "jump" => self.jump_mode = true,
                _ => {}
            },
            EditorPick::JumpHost => self.form.options_mut().jump_host = Some(id.to_owned()),
            EditorPick::Group => self.form.set(FieldId::Group, value),
            EditorPick::Icon => {
                self.icon.update(cx, |field, cx| field.set_text(value, cx));
                self.form.options_mut().icon = (!value.is_empty()).then(|| value.to_owned());
            }
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// Activates a control: Enter or Space, a click, or Left and Right on a choice.
    #[allow(clippy::too_many_lines, reason = "one arm per control")]
    fn activate(
        &mut self,
        control: Control,
        step: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        let kind = self.form.kind();
        match control {
            Control::DynamicTitle => {
                let options = self.form.options_mut();
                options.disable_dynamic_title = !options.disable_dynamic_title;
            }
            Control::ClearOnConnect => {
                let options = self.form.options_mut();
                options.clear_on_connect = !options.clear_on_connect;
            }
            Control::AgentForward => {
                let options = self.form.options_mut();
                options.agent_forward = !options.agent_forward;
            }
            Control::X11 => {
                let options = self.form.options_mut();
                options.x11 = !options.x11;
            }
            Control::SessionEnd => {
                let choices: Vec<SessionEnd> = SESSION_END
                    .iter()
                    .map(|(end, _)| *end)
                    .filter(|end| *end != SessionEnd::Reconnect || kind != ProfileKind::Local)
                    .collect();
                let current = choices
                    .iter()
                    .position(|end| *end == self.form.options().session_end)
                    .unwrap_or(0);
                self.form.options_mut().session_end = choices[cycle(current, choices.len(), step)];
            }
            Control::SerialInput => {
                let choices = SERIAL_INPUT.map(|(mode, ..)| mode);
                let options = self.form.options_mut();
                options.serial_input = next_choice(&choices, options.serial_input, step);
            }
            Control::SerialOutput => {
                let choices = SERIAL_OUTPUT.map(|(mode, ..)| mode);
                let options = self.form.options_mut();
                options.serial_output = next_choice(&choices, options.serial_output, step);
            }
            Control::SerialInputNewlines | Control::SerialOutputNewlines => {
                let choices = SERIAL_NEWLINES.map(|(mode, _)| mode);
                let options = self.form.options_mut();
                let slot = if control == Control::SerialInputNewlines {
                    &mut options.serial_input_newlines
                } else {
                    &mut options.serial_output_newlines
                };
                *slot = next_choice(&choices, *slot, step);
            }
            Control::Group => cx.emit(ProfileEditorEvent::Pick(EditorPick::Group)),
            Control::Connection => cx.emit(ProfileEditorEvent::Pick(EditorPick::Connection)),
            Control::JumpHost => cx.emit(ProfileEditorEvent::Pick(EditorPick::JumpHost)),
            Control::Icon => cx.emit(ProfileEditorEvent::Pick(EditorPick::Icon)),
            Control::Tab(index) => self.tab = index,
            Control::Auth => {
                let enabled: Vec<Option<SshAuth>> =
                    AUTH.iter().filter(|a| a.3).map(|a| a.0).collect();
                let current = enabled
                    .iter()
                    .position(|a| *a == self.form.options().auth)
                    .unwrap_or(0);
                self.form.options_mut().auth = enabled[cycle(current, enabled.len(), step)];
            }
            Control::SetPassword => cx.emit(ProfileEditorEvent::SetPassword(self.target())),
            Control::Forget => cx.emit(ProfileEditorEvent::ForgetPassword(self.target())),
            Control::RemoveKey(index) => {
                let keys = &mut self.form.options_mut().private_keys;
                if index < keys.len() {
                    keys.remove(index);
                }
            }
            Control::AddKey => Self::add_key(window, cx),
            Control::ScriptRegex(index) | Control::ScriptOptional(index) => {
                if let Some(script) = self.form.options_mut().login_scripts.get_mut(index) {
                    if matches!(control, Control::ScriptRegex(_)) {
                        script.regex = !script.regex;
                    } else {
                        script.optional = !script.optional;
                    }
                }
            }
            Control::RemoveScript(index) => {
                let scripts = &mut self.form.options_mut().login_scripts;
                if index < scripts.len() {
                    scripts.remove(index);
                    self.build_inputs(window, cx);
                }
            }
            Control::AddScript => {
                self.form
                    .options_mut()
                    .login_scripts
                    .push(LoginScript::default());
                self.build_inputs(window, cx);
            }
            Control::PortKind(index) => {
                self.sync(cx);
                if let Some(port) = self.form.options_mut().forwarded_ports.get_mut(index) {
                    port.kind = match port.kind {
                        ForwardKind::Local => ForwardKind::Remote,
                        ForwardKind::Remote => ForwardKind::Dynamic,
                        ForwardKind::Dynamic => ForwardKind::Local,
                    };
                }
            }
            Control::RemovePort(index) => {
                self.sync(cx);
                let ports = &mut self.form.options_mut().forwarded_ports;
                if index < ports.len() {
                    ports.remove(index);
                    self.build_inputs(window, cx);
                }
            }
            Control::AddPort => {
                self.sync(cx);
                self.form
                    .options_mut()
                    .forwarded_ports
                    .push(dt_config::ForwardedPort {
                        host: "127.0.0.1".to_owned(),
                        ..dt_config::ForwardedPort::default()
                    });
                self.build_inputs(window, cx);
            }
            Control::Save => return self.save(window, cx),
            Control::Cancel => return cx.emit(ProfileEditorEvent::Cancelled),
            Control::Text(_)
            | Control::Color
            | Control::ScriptExpect(_)
            | Control::ScriptSend(_)
            | Control::PortBind(_)
            | Control::PortTarget(_)
            | Control::PortDescription(_) => {}
        }
        let count = self.controls().len().max(1);
        self.ring = self.ring.min(count - 1);
        cx.emit(ProfileEditorEvent::Focused);
        cx.notify();
    }

    fn add_key(window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add a private key".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                for path in paths {
                    this.form
                        .options_mut()
                        .private_keys
                        .push(path.display().to_string());
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(control) = self.controls().get(self.ring).copied() else {
            return;
        };
        let choice = matches!(control, Control::SessionEnd | Control::Auth);
        match event.keystroke.key.as_str() {
            "tab" => self.move_ring(event.keystroke.modifiers.shift, window, cx),
            "escape" => cx.emit(ProfileEditorEvent::Cancelled),
            "enter" | "space" if !event.is_held => self.activate(control, 1, window, cx),
            "right" | "down" if choice => self.activate(control, 1, window, cx),
            "left" | "up" if choice => self.activate(control, -1, window, cx),
            "right" if matches!(control, Control::Tab(_)) => {
                if let Control::Tab(index) = control {
                    let next = (index + 1) % tabs(self.form.kind()).len();
                    self.ring += 1;
                    self.ring = self.ring.min(self.controls().len() - 1);
                    self.activate(Control::Tab(next), 1, window, cx);
                }
            }
            _ => {}
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        match self.form.build(&self.config) {
            Ok(profile) => cx.emit(ProfileEditorEvent::Saved(Box::new(profile))),
            Err(error) => {
                self.error = Some(error);
                self.tab = 0;
                if let Some(index) = self
                    .controls()
                    .iter()
                    .position(|c| *c == Control::Text(error.field()))
                {
                    self.ring = index;
                    self.focus_current(window, cx);
                }
                cx.notify();
            }
        }
    }

    // --- rendering -----------------------------------------------------------------------

    fn focused(&self, control: Control) -> bool {
        self.controls().get(self.ring) == Some(&control)
    }

    fn ring_mark(&self, element: gpui::Stateful<Div>, control: Control) -> gpui::Stateful<Div> {
        let accent = self.theme.accent;
        element.when(self.focused(control), |e| {
            e.border_2().border_color(rgb(accent))
        })
    }

    fn label(&self, text: &str) -> Div {
        div()
            .mb_1()
            .text_color(Hsla::from(rgb(self.theme.foreground)).opacity(0.8))
            .child(SharedString::from(tr(text).to_owned()))
    }

    fn form_line(&self, title: &str, description: Option<&str>, control: impl IntoElement) -> Div {
        crate::settings_ui::form_line(
            SharedString::from(tr(title).to_owned()),
            description.map(|d| SharedString::from(tr(d).to_owned())),
            control,
            false,
            self.theme,
        )
    }

    fn clickable(
        &self,
        control: Control,
        element: gpui::Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        self.ring_mark(element, control)
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(index) = this.controls().iter().position(|c| *c == control) {
                    this.ring = index;
                }
                this.activate(control, 1, window, cx);
            }))
    }

    fn render_left(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let group = self.form.value(FieldId::Group);
        let group_label = if group.is_empty() {
            tr("Ungrouped").to_owned()
        } else {
            group.to_owned()
        };
        let end = self.form.options().session_end;
        let end_label = SESSION_END
            .iter()
            .find(|(e, _)| *e == end)
            .map_or(tr("Auto"), |(_, label)| tr(label));
        let name = self.text_entity(Control::Text(FieldId::Name));
        div()
            .flex()
            .flex_col()
            .w(px(260.0))
            .flex_none()
            .gap_3()
            .child(div().child(self.label("Name")).children(name))
            .child(div().child(self.label("Group")).child(self.clickable(
                Control::Group,
                select_button("editor-group", group_label, true, theme),
                cx,
            )))
            .child(
                div().child(self.label("Icon")).child(
                    self.clickable(
                        Control::Icon,
                        div()
                            .id("editor-icon-row")
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                svg()
                                    .flex_none()
                                    .path(icons::for_font_awesome(
                                        self.form.options().icon.as_deref(),
                                    ))
                                    .size(px(16.0))
                                    .text_color(rgb(theme.foreground)),
                            )
                            .child(div().flex_1().child(select_button(
                                "editor-icon",
                                self.icon_label(),
                                true,
                                theme,
                            ))),
                        cx,
                    ),
                ),
            )
            .child(self.render_color(cx))
            .child(self.form_line(
                "Disable dynamic tab title",
                Some("Connection name will be used instead"),
                self.clickable(
                    Control::DynamicTitle,
                    toggle(
                        "editor-dynamic",
                        self.form.options().disable_dynamic_title,
                        true,
                        theme,
                    ),
                    cx,
                ),
            ))
            .child(
                self.form_line(
                    "When a session ends",
                    (end == SessionEnd::Auto)
                        .then_some("Only close the tab when session is explicitly terminated"),
                    self.clickable(
                        Control::SessionEnd,
                        select_button("editor-end", end_label, true, theme).min_w(px(110.0)),
                        cx,
                    ),
                ),
            )
            .when(self.connectable(), |column| {
                column.child(self.form_line(
                    "Clear terminal after connection",
                    None,
                    self.clickable(
                        Control::ClearOnConnect,
                        toggle(
                            "editor-clear",
                            self.form.options().clear_on_connect,
                            true,
                            theme,
                        ),
                        cx,
                    ),
                ))
            })
    }

    /// The Color field with a swatch that opens the color picker under it.
    fn render_color(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let current = parse_hex(self.color.read(cx).text());
        let swatch = div()
            .id("editor-color-swatch")
            .flex_none()
            .size(px(30.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.3))
            .bg(rgb(current.unwrap_or(theme.background)))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| this.toggle_picker(window, cx)));
        div()
            .child(self.label("Color"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(swatch)
                    .child(div().flex_1().child(self.color.clone())),
            )
            .children(
                self.picker
                    .as_ref()
                    .map(|(picker, _)| div().mt_2().child(picker.clone())),
            )
    }

    /// Opens the picker on the field's color, or on the accent color, or closes it.
    fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            self.focus_current(window, cx);
            cx.notify();
            return;
        }
        let initial = parse_hex(self.color.read(cx).text()).unwrap_or(self.theme.accent);
        let theme = self.theme;
        let picker = cx.new(|cx| ColorPicker::new(initial, theme, window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this, _, event, window, cx| {
            if let ColorPickerEvent::Picked(color) = event {
                let text = format_hex(*color);
                this.color.update(cx, |field, cx| field.set_text(&text, cx));
                this.sync(cx);
            }
            this.picker = None;
            this.focus_current(window, cx);
            cx.notify();
        });
        window.focus(&picker.read(cx).focus_handle());
        self.picker = Some((picker, subscription));
        cx.notify();
    }

    fn disabled_line(&self, index: usize, title: &str) -> Div {
        self.form_line(
            title,
            Some(NOT_SUPPORTED),
            toggle(("unsupported-option", index), false, false, self.theme),
        )
    }

    fn small_button(
        &self,
        control: Control,
        id: impl Into<gpui::ElementId>,
        text: &'static str,
        color: u32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = self.theme;
        self.clickable(
            control,
            div()
                .id(id.into())
                .ml_2()
                .px_3()
                .py_1()
                .rounded(px(4.0))
                .cursor_pointer()
                .bg(rgb(color))
                .text_color(rgb(theme.background))
                .child(text),
            cx,
        )
    }

    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    fn render_ssh_general(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let input = |id: FieldId| self.text_entity(Control::Text(id));
        let mut column = div().flex().flex_col().gap_3().child(
            div()
                .flex()
                .gap_2()
                .child(
                    div().flex_none().child(self.label("Connection")).child(
                        self.clickable(
                            Control::Connection,
                            select_button(
                                "editor-connection",
                                tr(if self.jump_mode {
                                    "Jump host"
                                } else {
                                    "Direct"
                                }),
                                true,
                                theme,
                            )
                            .min_w(px(110.0)),
                            cx,
                        ),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .child(self.label("Host"))
                        .children(input(FieldId::Host)),
                )
                .child(
                    div()
                        .w(px(90.0))
                        .child(self.label("Port"))
                        .children(input(FieldId::Port)),
                ),
        );
        if self.jump_mode {
            column = column.child(div().child(self.label("Jump host")).child(self.clickable(
                Control::JumpHost,
                select_button("editor-jump-host", self.jump_host_label(), true, theme),
                cx,
            )));
        }
        column = column.child(
            div()
                .child(self.label("Username"))
                .children(input(FieldId::User)),
        );
        let auth = self.form.options().auth;
        let buttons = AUTH
            .iter()
            .enumerate()
            .map(|(index, (value, label, icon, enabled))| {
                let button = radio_button(
                    ("editor-auth", index),
                    tr(label),
                    Some(*icon),
                    *value == auth,
                    *enabled,
                    theme,
                );
                if *enabled {
                    let value = *value;
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.form.options_mut().auth = value;
                        cx.notify();
                    }))
                } else {
                    button
                }
            })
            .collect();
        column = column.child(
            div().child(self.label("Authentication method")).child(
                self.ring_mark(
                    div()
                        .id("auth-group")
                        .rounded(px(4.0))
                        .child(radio_group(buttons)),
                    Control::Auth,
                ),
            ),
        );
        if self.password_shown() {
            column = column.child(
                self.form_line(
                    "Password",
                    Some("Save a password in the keychain"),
                    div()
                        .flex()
                        .child(self.small_button(
                            Control::SetPassword,
                            "editor-set-password",
                            "Set password",
                            theme.ansi[2],
                            cx,
                        ))
                        .child(self.small_button(
                            Control::Forget,
                            "editor-forget",
                            "Forget",
                            theme.ansi[1],
                            cx,
                        )),
                ),
            );
        }
        if self.keys_shown() {
            let mut keys = div().flex().flex_col().gap_1();
            for (index, path) in self.form.options().private_keys.iter().enumerate() {
                keys = keys.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_1()
                        .pl_3()
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.1))
                        .child(
                            svg()
                                .path(icons::KEY)
                                .size(px(14.0))
                                .text_color(rgb(theme.foreground)),
                        )
                        .child(div().flex_1().child(path.clone()))
                        .child(
                            self.clickable(
                                Control::RemoveKey(index),
                                div()
                                    .id(("editor-remove-key", index))
                                    .p_1()
                                    .cursor_pointer()
                                    .child(
                                        svg()
                                            .path(icons::DELETE)
                                            .size(px(14.0))
                                            .text_color(rgb(theme.ansi[1])),
                                    ),
                                cx,
                            ),
                        ),
                );
            }
            column = column.child(
                div().child(self.label("Private keys")).child(keys).child(
                    self.clickable(
                        Control::AddKey,
                        div()
                            .id("editor-add-key")
                            .mt_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_1()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .bg(rgb(theme.chrome))
                            .child(
                                svg()
                                    .path(icons::FOLDER_OPEN)
                                    .size(px(14.0))
                                    .text_color(rgb(theme.foreground)),
                            )
                            .child(tr("Add a private key")),
                        cx,
                    ),
                ),
            );
        }
        column
    }

    fn render_general(&self, cx: &mut Context<Self>) -> Div {
        if self.form.kind() == ProfileKind::Ssh {
            return self.render_ssh_general(cx);
        }
        let mut column = div().flex().flex_col().gap_3();
        for spec in fields(self.form.kind()) {
            if matches!(spec.id, FieldId::Name | FieldId::Group) {
                continue;
            }
            column = column.child(
                div()
                    .child(self.label(spec.label))
                    .children(self.text_entity(Control::Text(spec.id))),
            );
        }
        if self.form.kind() == ProfileKind::Serial {
            column = self.render_serial_modes(column, cx);
            for (index, title) in [
                "Data bits",
                "Stop bits",
                "Parity",
                "RTS / CTS",
                "XON / XOFF",
            ]
            .iter()
            .enumerate()
            {
                column = column.child(self.disabled_line(index, title));
            }
        }
        column
    }

    /// Tabby's stream processing rows: input mode, input newlines, output mode, output newlines.
    fn render_serial_modes(&self, column: Div, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let options = self.form.options();
        let input = SERIAL_INPUT
            .iter()
            .find(|(mode, ..)| *mode == options.serial_input)
            .map_or(("Normal", None), |(_, name, about)| (*name, Some(*about)));
        let output = SERIAL_OUTPUT
            .iter()
            .find(|(mode, ..)| *mode == options.serial_output)
            .map_or(("Normal", None), |(_, name, about)| (*name, Some(*about)));
        let newline = |value: SerialNewlines| {
            SERIAL_NEWLINES
                .iter()
                .find(|(mode, _)| *mode == value)
                .map_or("Keep", |(_, name)| *name)
        };
        let rows = [
            (Control::SerialInput, "Input mode", input.0, input.1),
            (
                Control::SerialInputNewlines,
                "Input newlines",
                newline(options.serial_input_newlines),
                None,
            ),
            (Control::SerialOutput, "Output mode", output.0, output.1),
            (
                Control::SerialOutputNewlines,
                "Output newlines",
                newline(options.serial_output_newlines),
                None,
            ),
        ];
        rows.into_iter().enumerate().fold(
            column,
            |column, (index, (control, title, value, about))| {
                column.child(
                    self.form_line(
                        title,
                        about,
                        self.clickable(
                            control,
                            select_button(("editor-serial-mode", index), tr(value), true, theme)
                                .min_w(px(110.0)),
                            cx,
                        ),
                    ),
                )
            },
        )
    }

    fn render_scripts(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let mut column = div().flex().flex_col().gap_2();
        for (index, ((expect, send), script)) in self
            .scripts
            .iter()
            .zip(&self.form.options().login_scripts)
            .enumerate()
        {
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(expect.clone()))
                    .child(div().flex_1().child(send.clone()))
                    .child(self.clickable(
                        Control::ScriptRegex(index),
                        toggle(("script-regex", index), script.regex, true, theme),
                        cx,
                    ))
                    .child(self.clickable(
                        Control::ScriptOptional(index),
                        toggle(("script-optional", index), script.optional, true, theme),
                        cx,
                    ))
                    .child(
                        self.clickable(
                            Control::RemoveScript(index),
                            div()
                                .id(("script-remove", index))
                                .p_1()
                                .cursor_pointer()
                                .child(
                                    svg()
                                        .path(icons::DELETE)
                                        .size(px(14.0))
                                        .text_color(rgb(theme.ansi[1])),
                                ),
                            cx,
                        ),
                    ),
            );
        }
        column.child(
            self.clickable(
                Control::AddScript,
                div()
                    .id("script-add")
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .bg(rgb(theme.chrome))
                    .child(
                        svg()
                            .path(icons::PLUS)
                            .size(px(14.0))
                            .text_color(rgb(theme.foreground)),
                    )
                    .child(tr("Add")),
                cx,
            ),
        )
    }

    /// Tabby's Ports page: kind, listen address, target, description, and remove, per port.
    fn render_ports(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let mut column = div().flex().flex_col().gap_2();
        for (index, (fields, port)) in self
            .ports
            .iter()
            .zip(&self.form.options().forwarded_ports)
            .enumerate()
        {
            let kind = match port.kind {
                ForwardKind::Local => "Local",
                ForwardKind::Remote => "Remote",
                ForwardKind::Dynamic => "Dynamic",
            };
            let target = if port.kind == ForwardKind::Dynamic {
                div()
                    .flex_1()
                    .text_color(Hsla::from(rgb(theme.foreground)).opacity(0.5))
                    .child(tr("SOCKS proxy"))
            } else {
                div().flex_1().child(fields[1].clone())
            };
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.clickable(
                        Control::PortKind(index),
                        select_button(("port-kind", index), tr(kind), true, theme).w(px(100.0)),
                        cx,
                    ))
                    .child(div().w(px(150.0)).child(fields[0].clone()))
                    .child(div().child("\u{2192}"))
                    .child(target)
                    .child(div().w(px(130.0)).child(fields[2].clone()))
                    .child(
                        self.clickable(
                            Control::RemovePort(index),
                            div()
                                .id(("port-remove", index))
                                .p_1()
                                .cursor_pointer()
                                .child(
                                    svg()
                                        .path(icons::DELETE)
                                        .size(px(14.0))
                                        .text_color(rgb(theme.ansi[1])),
                                ),
                            cx,
                        ),
                    ),
            );
        }
        column.child(
            self.clickable(
                Control::AddPort,
                div()
                    .id("port-add")
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .bg(rgb(theme.chrome))
                    .child(
                        svg()
                            .path(icons::PLUS)
                            .size(px(14.0))
                            .text_color(rgb(theme.foreground)),
                    )
                    .child(tr("Add a port")),
                cx,
            ),
        )
    }

    fn render_right(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let titles = tabs(self.form.kind());
        let nav = crate::settings_ui::nav_tabs(
            titles
                .iter()
                .enumerate()
                .map(|(index, title)| {
                    let tab = crate::settings_ui::nav_tab(
                        ("editor-tab", index),
                        title,
                        index == self.tab,
                        theme,
                    );
                    self.clickable(Control::Tab(index), tab, cx)
                })
                .collect(),
        );
        let content: AnyElement = match self.tab_title() {
            "General" => self.render_general(cx).into_any_element(),
            "Login scripts" => self.render_scripts(cx).into_any_element(),
            "Ports" => self.render_ports(cx).into_any_element(),
            other => {
                let mut list = div().flex().flex_col();
                if other == "Advanced" && self.form.kind() == ProfileKind::Ssh {
                    list = list.child(self.form_line(
                        "X11 forwarding",
                        None,
                        self.clickable(
                            Control::X11,
                            toggle("editor-x11", self.form.options().x11, true, theme),
                            cx,
                        ),
                    ));
                    list = list.child(self.form_line(
                        "Agent forwarding",
                        None,
                        self.clickable(
                            Control::AgentForward,
                            toggle(
                                "editor-agent-forward",
                                self.form.options().agent_forward,
                                true,
                                theme,
                            ),
                            cx,
                        ),
                    ));
                }
                for (index, title) in unsupported_items(self.form.kind(), other)
                    .iter()
                    .enumerate()
                {
                    list = list.child(self.disabled_line(index, title));
                }
                list.into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(nav)
            .child(content)
    }
}

impl Render for ProfileEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let title = {
            let name = self.form.value(FieldId::Name).trim().to_owned();
            if name.is_empty() {
                "New profile".to_owned()
            } else {
                name
            }
        };
        let card = div()
            .id("profile-editor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .occlude()
            .w(px(920.0))
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .rounded(px(6.0))
            .bg(rgb(theme.panel))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.1))
                    .text_size(px(20.0))
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .gap_4()
                    .p_4()
                    .child(self.render_left(cx))
                    .child(self.render_right(cx)),
            )
            .children(self.error.map(|error| {
                div()
                    .px_4()
                    .text_color(rgb(theme.ansi[1]))
                    .child(error.to_string())
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.1))
                    .child(self.small_button(
                        Control::Save,
                        "profile-save",
                        "Save",
                        theme.accent,
                        cx,
                    ))
                    .child(self.small_button(
                        Control::Cancel,
                        "profile-cancel",
                        "Cancel",
                        theme.ansi[1],
                        cx,
                    )),
            );
        // A modal over the settings page, as Tabby's dialog.
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(Hsla::from(rgb(0x00_00_00)).opacity(0.5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .font(font(FONT_FAMILY))
            .text_size(px(14.0))
            .text_color(rgb(theme.foreground))
            .child(card)
    }
}
