//! Configuration schema. Option names follow Tabby where an equivalent exists.

use crate::migrate::CURRENT_VERSION;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Settings that may be synchronized between devices.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub general: General,
    pub appearance: Appearance,
    pub terminal: TerminalSettings,
    /// Tabby's SSH settings page.
    pub ssh: SshSettings,
    /// User overrides by action id. An empty list disables the action.
    pub hotkeys: BTreeMap<String, Vec<String>>,
    pub profiles: Vec<ProfileConfig>,
    pub groups: Vec<ProfileGroup>,
    /// Profile ids hidden from the selector, as Tabby's `profileBlacklist`.
    pub profile_blacklist: Vec<String>,
    /// Kind used by quick connect first, as Tabby's `defaultQuickConnectProvider`.
    pub default_quick_connect: String,
    /// Module on/off choices. A missing entry uses the module default.
    pub modules: BTreeMap<String, bool>,
    /// Settings owned by each module.
    pub module_settings: BTreeMap<String, toml::Table>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            general: General::default(),
            appearance: Appearance::default(),
            terminal: TerminalSettings::default(),
            ssh: SshSettings::default(),
            hotkeys: BTreeMap::new(),
            profiles: Vec::new(),
            groups: Vec::new(),
            profile_blacklist: Vec::new(),
            default_quick_connect: "ssh".to_owned(),
            modules: BTreeMap::new(),
            module_settings: BTreeMap::new(),
        }
    }
}

impl Config {
    /// Brings out-of-range values back to what the application can run with.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        let bounded = |value: f32, fallback: f32, min: f32, max: f32| {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                fallback
            }
        };
        let terminal = &mut self.terminal;
        terminal.font_size = bounded(terminal.font_size, defaults.terminal.font_size, 6.0, 48.0);
        terminal.line_padding = bounded(
            terminal.line_padding,
            defaults.terminal.line_padding,
            0.0,
            20.0,
        );
        terminal.padding = bounded(terminal.padding, defaults.terminal.padding, 0.0, 40.0);
        terminal.pane_resize_step = bounded(
            terminal.pane_resize_step,
            defaults.terminal.pane_resize_step,
            0.1,
            0.9,
        );
        terminal.scrollback = terminal.scrollback.clamp(100, 200_000);
        terminal.minimum_contrast_ratio = bounded(
            terminal.minimum_contrast_ratio,
            defaults.terminal.minimum_contrast_ratio,
            1.0,
            21.0,
        );
        // Tabby's weight inputs: 100 to 900 in steps of 100.
        let weight = |value: u16| (value.clamp(100, 900) + 50) / 100 * 100;
        terminal.font_weight = weight(terminal.font_weight);
        terminal.font_weight_bold = weight(terminal.font_weight_bold);
        let appearance = &mut self.appearance;
        appearance.opacity = bounded(appearance.opacity, 1.0, 0.1, 1.0);
        // Tabby's spaciness slider: 0.6 to 1.4.
        appearance.spaciness = bounded(appearance.spaciness, 1.0, 0.6, 1.4);
        // The provisional built-in themes became the owner's (2026-11-26).
        if let Some((_, new)) = RENAMED_UI_THEMES
            .iter()
            .find(|(old, _)| *old == appearance.theme)
        {
            (*new).clone_into(&mut appearance.theme);
        }
        // Older configs name one key in `key_file`; it is the first private key now.
        for ssh in self.profiles.iter_mut().filter_map(|p| p.ssh.as_mut()) {
            if let Some(key) = ssh.key_file.take()
                && ssh.private_keys.is_empty()
            {
                ssh.private_keys.push(key);
            }
        }
    }
}

/// Application behavior.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct General {
    pub recover_tabs: bool,
    pub enable_welcome_tab: bool,
    pub default_profile: Option<String>,
    /// Interface language as a locale code (`it-IT`), as Tabby's `language`. `None` follows
    /// the system.
    pub language: Option<String>,
}

impl Default for General {
    fn default() -> Self {
        Self {
            recover_tabs: true,
            enable_welcome_tab: true,
            default_profile: None,
            language: None,
        }
    }
}

/// Side of the screen the window docks to, as Tabby's `appearance.dock`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Dock {
    #[default]
    Off,
    Top,
    Left,
    Right,
    Bottom,
}

/// Side of the window that holds the tab bar.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TabsLocation {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

/// Window frame, as Tabby's `appearance.frame`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowFrame {
    /// Decorations drawn by the desktop.
    Native,
    /// The tab bar holds the window controls.
    #[default]
    Thin,
    /// Thin plus a title bar.
    Full,
}

/// When each pane shows its header bar (owner, 2026-11-27).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PaneHeader {
    /// Only while the tab holds two panes or more.
    #[default]
    Split,
    Always,
    Never,
}

/// Which color scheme applies, as Tabby's `appearance.colorSchemeMode`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SchemeMode {
    /// Follows the desktop's light or dark appearance.
    Auto,
    #[default]
    Dark,
    Light,
}

/// Tabby's only built-in UI theme: the interface colors follow the terminal color scheme.
pub const FOLLOW_SCHEME: &str = "Follow the color scheme";

/// The default UI theme (owner, 2026-11-27; Dusk Raccoon before). "Follow the color scheme"
/// stays a choice, and a config that saved another theme keeps it.
pub const DEFAULT_UI_THEME: &str = "Dusk Term";

/// The UI theme chosen by the desktop's light or dark preference: [`Appearance::dark_theme`] on a
/// dark system, [`Appearance::light_theme`] on a light one (owner, 2026-11-27).
pub const FOLLOW_SYSTEM: &str = "Follow the system theme";

/// The light theme of [`FOLLOW_SYSTEM`] by default.
pub const DEFAULT_LIGHT_UI_THEME: &str = "Light Raccoon";

/// The color scheme that goes with the UI theme in effect, the default of new configs (owner,
/// 2026-11-27). A scheme saved by name is kept.
pub const FOLLOW_UI_THEME: &str = "Follow the UI theme";

/// Built-in UI theme names that were renamed: a saved old name loads as the new one.
const RENAMED_UI_THEMES: [(&str, &str); 2] =
    [("Dusk", "Dusk Raccoon"), ("Dusk Light", "Light Raccoon")];

/// Window and tab appearance.
#[allow(clippy::struct_excessive_bools, reason = "independent user settings")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Appearance {
    /// The UI theme by name, as Tabby's `appearance.theme`.
    pub theme: String,
    /// The UI theme on a dark system under [`FOLLOW_SYSTEM`].
    pub dark_theme: String,
    /// The UI theme on a light system under [`FOLLOW_SYSTEM`].
    pub light_theme: String,
    pub tabs_location: TabsLocation,
    pub flex_tabs: bool,
    pub cycle_tabs: bool,
    pub last_tab_closes_window: bool,
    /// The dark color scheme, as Tabby's `terminal.colorScheme`, or [`FOLLOW_UI_THEME`].
    pub color_scheme: String,
    /// The light color scheme, as Tabby's `terminal.lightColorScheme`, or [`FOLLOW_UI_THEME`].
    pub light_color_scheme: String,
    pub color_scheme_mode: SchemeMode,
    pub opacity: f32,
    pub blur: bool,
    pub spaciness: f32,
    pub frame: WindowFrame,
    /// Keeps the tab bar in fullscreen, as Tabby's `appearance.tabsInFullscreen`.
    pub tabs_in_fullscreen: bool,
    /// Transitions of tabs and overlays, as Tabby's `accessibility.animations`.
    pub animations: bool,
    /// Schemes the user made, as Tabby's `terminal.customColorSchemes`. Found by name before the
    /// built-in ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_color_schemes: Vec<CustomColorScheme>,
    /// Tabby's docking: the window snaps to a side of the screen and the toggle-window hotkey
    /// shows and hides it.
    pub dock: Dock,
    pub dock_always_on_top: bool,
    /// Size away from the docked edge, as a fraction of the screen.
    pub dock_fill: f32,
    /// Size along the docked edge, as a fraction of the screen.
    pub dock_space: f32,
    /// The interface font family; absent means the system's UI font. The terminal's font is
    /// `terminal.font_family`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_font: Option<String>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: DEFAULT_UI_THEME.to_owned(),
            dark_theme: DEFAULT_UI_THEME.to_owned(),
            light_theme: DEFAULT_LIGHT_UI_THEME.to_owned(),
            tabs_location: TabsLocation::Top,
            flex_tabs: false,
            cycle_tabs: true,
            last_tab_closes_window: true,
            color_scheme: FOLLOW_UI_THEME.to_owned(),
            light_color_scheme: FOLLOW_UI_THEME.to_owned(),
            color_scheme_mode: SchemeMode::Dark,
            opacity: 1.0,
            blur: false,
            spaciness: 1.0,
            frame: WindowFrame::Thin,
            tabs_in_fullscreen: false,
            animations: true,
            custom_color_schemes: Vec::new(),
            dock: Dock::Off,
            dock_always_on_top: true,
            dock_fill: 0.5,
            dock_space: 1.0,
            ui_font: None,
        }
    }
}

/// Cursor shape.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyle {
    #[default]
    Block,
    Beam,
    Underline,
}

/// Right mouse button action.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RightClick {
    #[default]
    Menu,
    Paste,
    Off,
}

/// The key that must be held to open a link, as Tabby's `clickableLinks.modifier`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkModifier {
    /// Tabby's default: a plain click opens the link.
    #[default]
    None,
    Ctrl,
    Alt,
    Shift,
    Meta,
}

/// Bell behavior.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Bell {
    #[default]
    Off,
    Visual,
    Notify,
}

/// Which SSH agent Windows connects to, as Tabby's `ssh.agentType`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentType {
    /// OpenSSH's agent pipe when it exists, else Pageant when it runs.
    #[default]
    Auto,
    Pageant,
    /// A named pipe, `agent_path` or OpenSSH's default one.
    Pipe,
}

/// SSH behavior, as Tabby's `ssh` settings.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SshSettings {
    /// Asks before closing a tab with a live connection, as Tabby's `ssh.warnOnClose`.
    pub warn_on_close: bool,
    /// Checks server keys against the trusted ones, as Tabby's `ssh.verifyHostKeys`. Off accepts
    /// every key without asking.
    pub verify_host_keys: bool,
    /// The agent used on Windows, as Tabby's `ssh.agentType`.
    pub agent_type: AgentType,
    /// The agent's named pipe for [`AgentType::Pipe`], as Tabby's `ssh.agentPath`.
    pub agent_path: Option<String>,
}

impl Default for SshSettings {
    fn default() -> Self {
        Self {
            warn_on_close: false,
            verify_host_keys: true,
            agent_type: AgentType::Auto,
            agent_path: None,
        }
    }
}

/// Terminal behavior.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TerminalSettings {
    pub font_family: Option<String>,
    pub font_size: f32,
    /// Extra space above and below each line, in pixels, as Tabby's `terminal.linePadding`.
    pub line_padding: f32,
    /// Space between the text and each edge of the pane, in pixels. Tabby insets the terminal
    /// by `max(0, 30 px × spaciness − 15 px)`, 15 px at its default spaciness.
    pub padding: f32,
    pub ligatures: bool,
    pub cursor: CursorStyle,
    pub cursor_blink: bool,
    pub scrollback: usize,
    pub copy_on_select: bool,
    pub right_click: RightClick,
    pub paste_on_middle_click: bool,
    pub warn_on_multiline_paste: bool,
    pub scroll_on_input: bool,
    pub word_separator: String,
    pub bell: Bell,
    pub shell_integration: bool,
    pub pane_resize_step: f32,
    pub focus_follows_mouse: bool,
    /// The header bar on top of each pane: title, split, maximize and close.
    pub pane_header: PaneHeader,
    /// Hides the tab number, as Tabby's `terminal.hideTabIndex`.
    pub hide_tab_index: bool,
    /// Profile id for new tabs, as Tabby's `terminal.profile`. `None` is the first shell.
    pub default_profile: Option<String>,
    /// Recent profiles listed first in the selector, as Tabby's `showRecentProfiles`.
    pub show_recent_profiles: usize,
    /// Detected shells appear in the selector, as Tabby's `showBuiltinProfiles`.
    pub show_builtin_profiles: bool,
    /// CSS-style weights, as Tabby's `terminal.fontWeight` and `terminal.fontWeightBold`.
    pub font_weight: u16,
    pub font_weight_bold: u16,
    /// Family for characters missing from the main font, as Tabby's `terminal.fallbackFont`.
    pub fallback_font: Option<String>,
    /// Text is lightened or darkened up to this contrast, as Tabby's `minimumContrastRatio`.
    pub minimum_contrast_ratio: f32,
    /// Tab bar options, as Tabby's `terminal.showTabProfileIcon`, `hideCloseButton` and
    /// `hideTabOptionsButton`.
    pub show_tab_profile_icon: bool,
    pub hide_close_button: bool,
    pub hide_tab_options_button: bool,
    /// Generated 256-color palette, as Tabby's `terminal.paletteGenerate` and
    /// `paletteHarmonious`.
    pub palette_generate: bool,
    pub palette_harmonious: bool,
    /// Bold text in colors 0 to 7 uses 8 to 15, as Tabby's `drawBoldTextInBrightColors`.
    pub bold_is_bright: bool,
    /// Wraps pastes in bracketed-paste markers when the program asks, as Tabby's
    /// `bracketedPaste`.
    pub bracketed_paste: bool,
    /// Tabby's `replaceNewlinesWithSpacesOnPaste` and `trimWhitespaceOnPaste`.
    pub replace_line_breaks_on_paste: bool,
    pub trim_whitespace_on_paste: bool,
    /// Marks the window as needing attention on a bell, as Tabby's `bellFlashFrame`.
    pub bell_flash_frame: bool,
    /// Opens a terminal tab at start, as Tabby's `terminal.autoOpen`.
    pub auto_open: bool,
    pub link_modifier: LinkModifier,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            font_family: None,
            // Tabby's defaults: 14 px, no line padding, ligatures off.
            font_size: 14.0,
            line_padding: 0.0,
            padding: 15.0,
            ligatures: false,
            cursor: CursorStyle::Block,
            cursor_blink: true,
            scrollback: 10_000,
            copy_on_select: false,
            right_click: RightClick::Menu,
            // Linux desktops already paste the primary selection on middle click.
            paste_on_middle_click: !cfg!(target_os = "linux"),
            warn_on_multiline_paste: true,
            scroll_on_input: true,
            word_separator: " ()[]{}'\"".to_owned(),
            bell: Bell::Off,
            shell_integration: true,
            pane_resize_step: 0.1,
            focus_follows_mouse: false,
            pane_header: PaneHeader::Split,
            hide_tab_index: false,
            default_profile: None,
            show_recent_profiles: 3,
            show_builtin_profiles: true,
            font_weight: 400,
            font_weight_bold: 700,
            fallback_font: None,
            minimum_contrast_ratio: 4.0,
            show_tab_profile_icon: false,
            hide_close_button: false,
            hide_tab_options_button: false,
            palette_generate: false,
            palette_harmonious: false,
            bold_is_bright: true,
            bracketed_paste: true,
            replace_line_breaks_on_paste: false,
            trim_whitespace_on_paste: true,
            bell_flash_frame: false,
            auto_open: true,
            link_modifier: LinkModifier::None,
        }
    }
}

/// A user-defined local profile.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ProfileConfig {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: Option<String>,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub group: Option<String>,
    /// Makes this an SSH connection. Secrets are never stored here.
    pub ssh: Option<SshProfile>,
    /// Makes this a Telnet connection.
    pub telnet: Option<TelnetProfile>,
    /// Makes this a serial connection.
    pub serial: Option<SerialProfile>,
    /// Keeps the profile name as tab title, as Tabby's `disableDynamicTitle`.
    pub disable_dynamic_title: bool,
    /// What a tab does when its session ends, as Tabby's `behaviorOnSessionEnd`.
    pub behavior_on_session_end: SessionEnd,
    /// Clears the terminal once connected, as Tabby's `clearServiceMessagesOnConnect`.
    pub clear_on_connect: bool,
}

/// What a tab does when its session ends.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionEnd {
    /// Closes the tab only after a clean exit.
    #[default]
    Auto,
    Keep,
    Reconnect,
    Close,
}

/// How an SSH profile authenticates. `None` on the profile tries every method, as Tabby's Auto.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAuth {
    Password,
    PublicKey,
    Agent,
    KeyboardInteractive,
}

/// Where a Telnet profile connects.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TelnetProfile {
    pub host: String,
    #[serde(default = "default_telnet_port")]
    pub port: u16,
    /// Text sent when the output shows `expect`, as Tabby's login scripts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_scripts: Vec<LoginScript>,
}

/// Kind of a forwarded port, as Tabby's `PortForwardType`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ForwardKind {
    /// A port on this machine reaching a target from the server.
    #[default]
    Local,
    /// A port on the server reaching a target from this machine.
    Remote,
    /// A SOCKS proxy on this machine.
    Dynamic,
}

/// One forwarded port of an SSH profile.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ForwardedPort {
    pub kind: ForwardKind,
    /// The listening address; Tabby's `host`.
    pub host: String,
    pub port: u16,
    pub target_address: String,
    pub target_port: u16,
    pub description: String,
}

const fn default_telnet_port() -> u16 {
    23
}

/// Which port a serial profile opens.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SerialProfile {
    pub port: String,
    #[serde(default = "default_baud")]
    pub baud: u32,
    /// Text sent when the output shows `expect`, as Tabby's login scripts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_scripts: Vec<LoginScript>,
    /// As Tabby's `inputMode`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub input_mode: SerialInputMode,
    /// As Tabby's `outputMode`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub output_mode: SerialOutputMode,
    /// As Tabby's `inputNewlines`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub input_newlines: SerialNewlines,
    /// As Tabby's `outputNewlines`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub output_newlines: SerialNewlines,
}

impl Default for SerialProfile {
    fn default() -> Self {
        Self {
            port: String::new(),
            baud: default_baud(),
            login_scripts: Vec::new(),
            input_mode: SerialInputMode::default(),
            output_mode: SerialOutputMode::default(),
            input_newlines: SerialNewlines::default(),
            output_newlines: SerialNewlines::default(),
        }
    }
}

/// How typed keys reach a serial port, as Tabby's `inputMode` (`null` is `normal`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SerialInputMode {
    /// Sent as typed.
    #[default]
    Normal,
    LocalEcho,
    /// A line editor: sent on Enter.
    Readline,
    /// A line editor of hex bytes.
    ReadlineHex,
}

/// How serial output is shown, as Tabby's `outputMode` (`null` is `text`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialOutputMode {
    #[default]
    Text,
    /// A hexdump.
    Hex,
}

/// Newline conversion of serial data, as Tabby's `inputNewlines` and `outputNewlines`
/// (`null` is `keep`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialNewlines {
    #[default]
    Keep,
    Strip,
    Cr,
    Lf,
    #[serde(rename = "crlf")]
    CrLf,
    /// A CR before every LF.
    ImplicitCr,
    /// An LF after every CR.
    ImplicitLf,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

const fn default_baud() -> u32 {
    9600
}

/// A color scheme the user made: `#rrggbb` colors, the 16 ANSI ones in order.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomColorScheme {
    pub name: String,
    pub foreground: String,
    pub background: String,
    pub cursor: String,
    pub colors: Vec<String>,
}

/// Where an SSH profile connects.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SshProfile {
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    /// Empty asks at each connection, as Tabby's "Ask every time".
    #[serde(default)]
    pub user: String,
    /// Authentication method; `None` is Tabby's Auto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<SshAuth>,
    /// Private key files, tried in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub private_keys: Vec<String>,
    /// Read from older configs only; moved into `private_keys` on load.
    #[serde(default, skip_serializing)]
    pub key_file: Option<String>,
    /// Text sent when the output shows `expect`, as Tabby's login scripts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_scripts: Vec<LoginScript>,
    /// Tabby's `forwardedPorts`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwarded_ports: Vec<ForwardedPort>,
    /// Lets the server use the local SSH agent, as Tabby's `agentForward`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_forward: bool,
    /// The SSH profile this one connects through, as Tabby's `jumpHost` (a profile id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump_host: Option<String>,
    /// Lets X clients on the server open windows here, as Tabby's `x11`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub x11: bool,
}

impl Default for SshProfile {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: default_ssh_port(),
            user: String::new(),
            auth: None,
            private_keys: Vec::new(),
            key_file: None,
            login_scripts: Vec::new(),
            forwarded_ports: Vec::new(),
            agent_forward: false,
            jump_host: None,
            x11: false,
        }
    }
}

/// One login script step. An empty `expect` at the start of the list is sent at connect.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct LoginScript {
    pub expect: String,
    pub send: String,
    /// `expect` is a regular expression instead of plain text.
    pub regex: bool,
    /// Skipped when the next output does not show `expect`.
    pub optional: bool,
}

const fn default_ssh_port() -> u16 {
    22
}

/// A profile group.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ProfileGroup {
    pub id: String,
    pub name: String,
    /// Parent group id, as Tabby's `parentGroupId`.
    pub parent: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
}

/// Device-local state, never synchronized.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct LocalState {
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    pub maximized: bool,
    /// Profile ids opened recently, newest first.
    pub recent_profiles: Vec<String>,
    /// Group ids collapsed in the profiles settings page.
    pub collapsed_groups: Vec<String>,
}
