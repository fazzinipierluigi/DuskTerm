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
    /// User overrides by action id. An empty list disables the action.
    pub hotkeys: BTreeMap<String, Vec<String>>,
    pub profiles: Vec<ProfileConfig>,
    pub groups: Vec<GroupConfig>,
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
            hotkeys: BTreeMap::new(),
            profiles: Vec::new(),
            groups: Vec::new(),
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
        terminal.pane_resize_step = bounded(
            terminal.pane_resize_step,
            defaults.terminal.pane_resize_step,
            0.01,
            0.5,
        );
        terminal.scrollback = terminal.scrollback.clamp(100, 200_000);
        let appearance = &mut self.appearance;
        appearance.opacity = bounded(appearance.opacity, 1.0, 0.1, 1.0);
        appearance.spaciness = bounded(appearance.spaciness, 1.0, 0.5, 2.0);
    }
}

/// Application behavior.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct General {
    pub recover_tabs: bool,
    pub enable_welcome_tab: bool,
    pub default_profile: Option<String>,
}

impl Default for General {
    fn default() -> Self {
        Self {
            recover_tabs: true,
            enable_welcome_tab: true,
            default_profile: None,
        }
    }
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

/// Window and tab appearance.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Appearance {
    pub tabs_location: TabsLocation,
    pub flex_tabs: bool,
    pub cycle_tabs: bool,
    pub last_tab_closes_window: bool,
    pub color_scheme: String,
    pub opacity: f32,
    pub blur: bool,
    pub spaciness: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            tabs_location: TabsLocation::Top,
            flex_tabs: false,
            cycle_tabs: true,
            last_tab_closes_window: true,
            color_scheme: "Dusk".to_owned(),
            opacity: 1.0,
            blur: false,
            spaciness: 1.0,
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

/// Bell behavior.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Bell {
    #[default]
    Off,
    Visual,
    Notify,
}

/// Terminal behavior.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TerminalSettings {
    pub font_family: Option<String>,
    pub font_size: f32,
    /// Extra space above and below each line, in pixels, as Tabby's `terminal.linePadding`.
    pub line_padding: f32,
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
    /// Hides the tab number, as Tabby's `terminal.hideTabIndex`.
    pub hide_tab_index: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            font_family: None,
            // Tabby's defaults: 14 px, no line padding, ligatures off.
            font_size: 14.0,
            line_padding: 0.0,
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
            hide_tab_index: false,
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
}

const fn default_baud() -> u32 {
    9600
}

/// Where an SSH profile connects.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SshProfile {
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    pub user: String,
    /// Private key file. Without one, the password is asked at each connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<String>,
    /// Text sent when the output shows `expect`, as Tabby's login scripts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_scripts: Vec<LoginScript>,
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
pub struct GroupConfig {
    pub id: String,
    pub name: String,
}

/// Device-local state, never synchronized.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct LocalState {
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    pub maximized: bool,
}
