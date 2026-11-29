//! Settings sections and fields, independent of the UI, in Tabby's order and wording.
#![allow(clippy::semicolon_if_nothing_returned, reason = "compact field tables")]

use crate::icons;
use dt_config::{
    Bell, Config, CursorStyle, Dock, LinkModifier, PaneHeader, RightClick, SchemeMode,
    TabsLocation, WindowFrame,
};
use dt_core::commands::Action;
use dt_core::i18n::Language;

/// A settings page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    Application,
    Appearance,
    Profiles,
    Terminal,
    ColorScheme,
    ConfigSync,
    Hotkeys,
    Plugins,
    #[cfg_attr(
        not(windows),
        allow(dead_code, reason = "Tabby shows Shell on Windows only")
    )]
    Shell,
    Ssh,
    Vault,
    Window,
    ConfigFile,
    /// `DuskTerm`'s AI assistant settings; Tabby has no such page.
    Ai,
    /// Module pages, as Tabby plugins add their own settings tab.
    QuickCommands,
    Highlight,
    TitleControl,
    Background,
    SaveOutput,
    /// The system stats bar module.
    Stats,
    /// The AI harnesses module.
    Harnesses,
}

/// Tabby's sidebar: Application, the prioritized pages, the other pages by title, Config file.
/// Shell exists only on Windows, as in Tabby.
#[cfg(not(windows))]
pub const SECTIONS: [Section; 20] = [
    Section::Application,
    Section::Appearance,
    Section::Profiles,
    Section::Terminal,
    Section::ColorScheme,
    Section::ConfigSync,
    Section::Hotkeys,
    Section::Plugins,
    Section::Ssh,
    Section::Vault,
    Section::Window,
    Section::ConfigFile,
    Section::Ai,
    Section::QuickCommands,
    Section::Highlight,
    Section::TitleControl,
    Section::Background,
    Section::SaveOutput,
    Section::Stats,
    Section::Harnesses,
];

#[cfg(windows)]
pub const SECTIONS: [Section; 21] = [
    Section::Application,
    Section::Appearance,
    Section::Profiles,
    Section::Terminal,
    Section::ColorScheme,
    Section::ConfigSync,
    Section::Hotkeys,
    Section::Plugins,
    Section::Shell,
    Section::Ssh,
    Section::Vault,
    Section::Window,
    Section::ConfigFile,
    Section::Ai,
    Section::QuickCommands,
    Section::Highlight,
    Section::TitleControl,
    Section::Background,
    Section::SaveOutput,
    Section::Stats,
    Section::Harnesses,
];

impl Section {
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Application => "Application",
            Self::Appearance => "Appearance",
            Self::Profiles => "Profiles & connections",
            Self::Terminal => "Terminal",
            Self::ColorScheme => "Color scheme",
            Self::ConfigSync => "Config sync",
            Self::Hotkeys => "Hotkeys",
            Self::Plugins => "Plugins",
            Self::Shell => "Shell",
            Self::Ssh => "SSH",
            Self::Vault => "Vault",
            Self::Window => "Window",
            Self::ConfigFile => "Config file",
            Self::Ai => "AI assistant",
            Self::QuickCommands => "Quick commands",
            Self::Highlight => "Highlight",
            Self::TitleControl => "Title control",
            Self::Background => "Background",
            Self::SaveOutput => "Save output",
            Self::Stats => "System stats",
            Self::Harnesses => "AI harnesses",
        }
    }

    /// The page's own heading: Tabby titles Profiles & connections "Profiles".
    #[must_use]
    pub const fn page_title(self) -> &'static str {
        match self {
            Self::Profiles => "Profiles",
            other => other.title(),
        }
    }

    /// Tabler counterparts of Tabby's sidebar icons.
    #[must_use]
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Application | Self::Window => icons::APP_WINDOW,
            Self::Appearance => icons::SWATCH,
            Self::Profiles => icons::PROFILES,
            Self::Terminal | Self::Harnesses => icons::TERMINAL,
            Self::ColorScheme => icons::PALETTE,
            Self::ConfigSync => icons::CLOUD,
            Self::Hotkeys => icons::KEYBOARD,
            Self::Plugins => icons::PUZZLE,
            Self::Shell => icons::LIST,
            Self::Ssh => icons::WORLD,
            Self::Vault => icons::KEY,
            Self::ConfigFile => icons::CODE,
            Self::Ai | Self::Stats => icons::CPU,
            Self::QuickCommands => icons::RUN,
            Self::Highlight => icons::EYE,
            Self::TitleControl => icons::PENCIL,
            Self::Background => icons::DESKTOP,
            Self::SaveOutput => icons::FILE,
        }
    }

    /// Prioritized pages come right after Application, before the gap, as Tabby.
    /// The module whose page this is. A module that is off or not built has no page, as a
    /// disabled module costs no UI.
    #[must_use]
    pub const fn module(self) -> Option<&'static str> {
        match self {
            Self::Ai => Some("ai"),
            Self::QuickCommands => Some("quick-cmds"),
            Self::Highlight => Some("highlight"),
            Self::TitleControl => Some("title-control"),
            Self::Background => Some("background"),
            Self::SaveOutput => Some("save-output"),
            Self::Stats => Some("stats"),
            Self::Harnesses => Some("harness"),
            Self::Ssh => Some("ssh"),
            Self::ConfigSync => Some("sync"),
            _ => None,
        }
    }

    /// Whether the page shows, given which modules are on.
    #[must_use]
    pub fn shown(self, enabled: impl Fn(&str) -> bool) -> bool {
        self.module().is_none_or(enabled)
    }

    #[must_use]
    pub const fn prioritized(self) -> bool {
        matches!(self, Self::Appearance | Self::Profiles | Self::Terminal)
    }

    /// Explanation shown above the rows.
    #[must_use]
    pub const fn note(self) -> Option<&'static str> {
        match self {
            Self::Hotkeys => Some("Press Enter, then the new keys. Escape cancels."),
            Self::Ai => Some(
                "Turn the module on under Plugins. Nothing is sent until you ask, and commands run only after you approve them.",
            ),
            Self::QuickCommands => Some(
                "Commands to type into the terminal from the Quick commands palette. Enter on a command deletes it.",
            ),
            Self::Highlight => {
                Some("Words and patterns colored in terminal output. Enter on a rule deletes it.")
            }
            Self::TitleControl => Some("Shortens tab titles. Turn the module on under Plugins."),
            Self::Background => {
                Some("An image behind the terminal text. Turn the module on under Plugins.")
            }
            Self::Stats => Some(
                "CPU, memory, disk and network of the machine the focused tab runs on: this computer, or the server of an SSH tab. Show or hide the bar from the command palette.",
            ),
            Self::Harnesses => Some(
                "Claude Code, Codex, OpenCode, Gemini CLI, pi and DeepSeek Harness, with the version each reports. Enter on one lists its actions: launch it, install or update it with its official command, or connect it to DuskTerm. Every command is shown before it runs.",
            ),
            Self::SaveOutput => Some(
                "Writes a pane's output to a text file as it arrives. Start it from the tab menu or the command palette. The log records everything the terminal shows, including echoed or pasted secrets. Keep the folder private.",
            ),
            _ => None,
        }
    }
}

/// How a field is edited.
#[derive(Clone, Copy)]
pub enum Kind {
    Toggle {
        get: fn(&Config) -> bool,
        set: fn(&mut Config, bool),
    },
    /// A dropdown of fixed choices.
    Choice {
        options: &'static [&'static str],
        get: fn(&Config) -> usize,
        set: fn(&mut Config, usize),
    },
    /// Tabby's `.btn-group` of radio buttons.
    Radio {
        options: &'static [&'static str],
        get: fn(&Config) -> usize,
        set: fn(&mut Config, usize),
    },
    /// A number changed in steps.
    Number {
        get: fn(&Config) -> String,
        step: fn(&mut Config, i32),
    },
    /// A button that opens a searchable picker, such as the font picker.
    Picker {
        picker: Picker,
        get: fn(&Config) -> String,
    },
    /// Tabby's Theme dropdown, whose choices include the custom theme files: see
    /// [`ui_theme_options`].
    UiTheme(ThemeSlot),
    /// Tabby's `h3` between groups of rows; the keyboard skips it.
    Heading,
    /// A Tabby row `DuskTerm` has no control for; the class says what the page does with it.
    Unsupported(Unsupported),
}

/// Why a row has no control, and so where it shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unsupported {
    /// No meaning in `DuskTerm` (web technology, Electron, devtools, a second renderer): never
    /// listed.
    Never,
    /// Listed, disabled, only on that platform.
    OtherPlatform(Platform),
    /// Planned: listed disabled, with its note.
    NotYet,
}

/// The operating systems a row can be tied to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Platform {
    Linux,
    Windows,
    MacOs,
}

impl Platform {
    /// The platform this build runs on.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Whether a page lists `row` on `platform`.
#[must_use]
pub const fn shown(row: &Field, platform: Platform) -> bool {
    match row.kind {
        Kind::Unsupported(Unsupported::Never) => false,
        Kind::Unsupported(Unsupported::OtherPlatform(only)) => {
            matches!(
                (only, platform),
                (Platform::Linux, Platform::Linux)
                    | (Platform::Windows, Platform::Windows)
                    | (Platform::MacOs, Platform::MacOs)
            )
        }
        _ => true,
    }
}

/// Which picker a `Kind::Picker` row opens.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Picker {
    Font,
    FallbackFont,
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    AiBaseUrl,
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    AiModel,
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    AiKey,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncGist,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncToken,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncPassphrase,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncNow,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncRestore,
    #[cfg_attr(not(feature = "tabby-import"), allow(dead_code))]
    TabbyImport,
    WordSeparators,
    TitlePrefix,
    TitleSuffix,
    BackgroundImage,
    /// The folder of output logs.
    LogDir,
    /// Tabby's `ssh.agentPath`, on Windows.
    #[cfg_attr(not(windows), allow(dead_code))]
    AgentPipePath,
    /// The updater's feed URL.
    #[cfg_attr(not(feature = "updater"), allow(dead_code))]
    UpdateChannel,
    UiFont,
    /// "Check for updates".
    #[cfg_attr(not(feature = "updater"), allow(dead_code))]
    UpdateCheck,
    /// The stats bar editor under the page's rows: Enter gives it the keyboard.
    #[cfg_attr(not(feature = "stats"), allow(dead_code))]
    StatsBar,
    /// The stats bar's items back to CPU, memory, disk and network.
    #[cfg_attr(not(feature = "stats"), allow(dead_code))]
    StatsReset,
    /// An AI harness, by its index in `dt_mod_harness::ALL`: Enter lists its actions.
    #[cfg_attr(not(feature = "harness"), allow(dead_code))]
    Harness(u8),
    /// Window > "Customize…": the custom UI theme editor.
    ThemeEditor,
}

/// One `form-line` of a page.
#[derive(Clone, Copy)]
pub struct Field {
    pub title: &'static str,
    pub description: Option<&'static str>,
    pub kind: Kind,
}

const TABS: [TabsLocation; 4] = [
    TabsLocation::Top,
    TabsLocation::Bottom,
    TabsLocation::Left,
    TabsLocation::Right,
];
#[cfg(windows)]
const AGENT_TYPES: [dt_config::AgentType; 3] = [
    dt_config::AgentType::Auto,
    dt_config::AgentType::Pageant,
    dt_config::AgentType::Pipe,
];
const RIGHT_CLICK: [RightClick; 3] = [RightClick::Menu, RightClick::Paste, RightClick::Off];

const fn toggle(
    title: &'static str,
    description: Option<&'static str>,
    get: fn(&Config) -> bool,
    set: fn(&mut Config, bool),
) -> Field {
    Field {
        title,
        description,
        kind: Kind::Toggle { get, set },
    }
}

const fn heading(title: &'static str) -> Field {
    Field {
        title,
        description: None,
        kind: Kind::Heading,
    }
}

const fn unsupported(
    title: &'static str,
    description: Option<&'static str>,
    class: Unsupported,
) -> Field {
    Field {
        title,
        description,
        kind: Kind::Unsupported(class),
    }
}

/// Steps a value and keeps it on Tabby's grid between `min` and `max`.
fn stepped(value: f32, step: i32, by: f32, min: f32, max: f32) -> f32 {
    let next = value + if step < 0 { -by } else { by };
    ((next / by).round() * by).clamp(min, max)
}

/// Shows a stepped value without float noise.
fn decimal(value: f32) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

const CONTRAST: Field = Field {
    title: "Minimum contrast ratio",
    description: None,
    kind: Kind::Number {
        get: |c| decimal(c.terminal.minimum_contrast_ratio),
        step: |c, step| {
            c.terminal.minimum_contrast_ratio =
                stepped(c.terminal.minimum_contrast_ratio, step, 0.5, 1.0, 21.0);
        },
    },
};

const APPLICATION: &[Field] = &[
    heading("Application settings"),
    Field {
        title: "Language",
        description: None,
        kind: Kind::Choice {
            options: &["Automatic", "English", "Italiano"],
            get: |c| {
                Language::CHOICES
                    .iter()
                    .position(|(code, _)| *code == c.general.language.as_deref())
                    .unwrap_or(0)
            },
            set: |c, index| {
                c.general.language = Language::CHOICES
                    .get(index)
                    .and_then(|(code, _)| *code)
                    .map(str::to_owned);
            },
        },
    },
    unsupported("Debugging", None, Unsupported::Never),
    Field {
        title: "Import from Tabby",
        description: Some(
            "Profiles, groups, hotkeys and settings; Tabby's files are never changed",
        ),
        kind: Kind::Picker {
            picker: Picker::TabbyImport,
            get: |_| "Preview...".to_owned(),
        },
    },
    heading("Accessibility"),
    toggle(
        "Enable animations",
        None,
        |c| c.appearance.animations,
        |c, on| c.appearance.animations = on,
    ),
    CONTRAST,
];

/// The updater's block of the Application page, shown while the module is on.
#[cfg(feature = "updater")]
const UPDATES: &[Field] = &[
    heading("Updates"),
    toggle(
        "Automatic Updates",
        Some("Check for a new version once a day at start"),
        |c| updater_settings(c).check_on_start,
        |c, on| set_module_value(c, "updater", "check_on_start", toml::Value::Boolean(on)),
    ),
    Field {
        title: "Update channel",
        description: Some(CHANNEL_DESCRIPTION),
        kind: Kind::Picker {
            picker: Picker::UpdateChannel,
            get: |c| channel_text(c, dt_mod_updater::current_version()),
        },
    },
    Field {
        title: "Check for updates",
        description: None,
        kind: Kind::Picker {
            picker: Picker::UpdateCheck,
            get: |_| dt_core::i18n::tr("Check").to_owned(),
        },
    },
];

#[cfg(feature = "updater")]
fn updater_settings(config: &Config) -> dt_mod_updater::Settings {
    dt_mod_updater::settings_from(config.module_settings.get(dt_mod_updater::ID))
}

#[cfg(feature = "updater")]
const CHANNEL_DESCRIPTION: &str =
    "Stable gets final releases; Canary also gets release candidates, alpha and beta builds";

/// The "Update channel" row's value for a build of version `current`.
#[cfg(feature = "updater")]
#[must_use]
pub fn channel_text(config: &Config, current: dt_mod_updater::Version) -> String {
    match updater_settings(config).channel_for(current) {
        dt_mod_updater::Channel::Stable => dt_core::i18n::tr("Stable"),
        dt_mod_updater::Channel::Canary => dt_core::i18n::tr("Canary"),
    }
    .to_owned()
}

/// The "Update channel" row's description; on Stable, a pre-release build says it stays.
#[cfg(feature = "updater")]
#[must_use]
pub fn channel_description(config: &Config, current: dt_mod_updater::Version) -> String {
    let mut text = dt_core::i18n::tr(CHANNEL_DESCRIPTION).to_owned();
    if current.is_prerelease()
        && updater_settings(config).channel_for(current) == dt_mod_updater::Channel::Stable
    {
        text.push_str(". ");
        text.push_str(dt_core::i18n::tr(
            "This version stays until a stable release is newer",
        ));
    }
    text
}

/// Saves the chosen update channel.
#[cfg(feature = "updater")]
pub fn set_channel(config: &mut Config, channel: dt_mod_updater::Channel) {
    set_module_value(
        config,
        dt_mod_updater::ID,
        "channel",
        toml::Value::String(channel.as_str().to_owned()),
    );
}

/// The "Check for updates" row's description: when the last check ran.
#[cfg(feature = "updater")]
#[must_use]
pub fn last_check_text(config: &Config) -> String {
    updater_settings(config).last_check.map_or_else(
        || dt_core::i18n::tr("Never checked").to_owned(),
        |seconds| {
            dt_core::i18n::tr_with(
                "Last checked: {date}",
                &[("date", &crate::sftp_format::date(Some(seconds)))],
            )
        },
    )
}

/// The module a row belongs to, for rows of a page that shows whatever the module's state.
fn row_module(title: &str) -> Option<&'static str> {
    match title {
        "Import from Tabby" => Some("tabby-import"),
        "Docking"
        | "Dock the terminal"
        | "Dock always on top"
        | "Docked terminal size"
        | "Docked terminal space" => Some("quake"),
        _ => None,
    }
}

/// `base` without the rows of modules that are off. Each distinct result is built once and
/// kept, as the pages are `'static` (a handful of combinations at most).
pub fn visible_fields(base: &'static [Field], enabled: impl Fn(&str) -> bool) -> &'static [Field] {
    type Key = (usize, Vec<&'static str>);
    static PAGES: std::sync::Mutex<Vec<(Key, &'static [Field])>> =
        std::sync::Mutex::new(Vec::new());
    let mut hidden: Vec<&'static str> = base
        .iter()
        .filter_map(|field| row_module(field.title))
        .filter(|module| !enabled(module))
        .collect();
    if hidden.is_empty() {
        return base;
    }
    hidden.sort_unstable();
    hidden.dedup();
    let key = (base.as_ptr() as usize, hidden);
    let Ok(mut pages) = PAGES.lock() else {
        return base;
    };
    if let Some((_, page)) = pages.iter().find(|(known, _)| *known == key) {
        return page;
    }
    let page: &'static [Field] = Box::leak(
        base.iter()
            .filter(|field| row_module(field.title).is_none_or(|module| !key.1.contains(&module)))
            .copied()
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    pages.push((key, page));
    page
}

/// The Application page with the Updates block before Accessibility.
#[cfg(feature = "updater")]
#[must_use]
pub fn application_with_updates() -> &'static [Field] {
    static PAGE: std::sync::OnceLock<&'static [Field]> = std::sync::OnceLock::new();
    PAGE.get_or_init(|| {
        let base = fields(Section::Application);
        let at = base
            .iter()
            .position(|field| field.title == "Accessibility")
            .unwrap_or(base.len());
        let mut page = base[..at].to_vec();
        page.extend_from_slice(UPDATES);
        page.extend_from_slice(&base[at..]);
        Box::leak(page.into_boxed_slice())
    })
}

const CURSORS: [CursorStyle; 3] = [
    CursorStyle::Block,
    CursorStyle::Beam,
    CursorStyle::Underline,
];

const APPEARANCE: &[Field] = &[
    Field {
        title: "Terminal font",
        description: Some("Included, Nerd Fonts (downloaded when chosen) or installed fonts"),
        kind: Kind::Picker {
            picker: Picker::Font,
            get: crate::fonts::label,
        },
    },
    Field {
        title: "Interface font",
        description: Some("Tabs, menus and settings; the system's interface font by default"),
        kind: Kind::Picker {
            picker: Picker::UiFont,
            get: |c| {
                c.appearance
                    .ui_font
                    .clone()
                    .unwrap_or_else(|| dt_core::i18n::tr("System default").to_owned())
            },
        },
    },
    Field {
        title: "Font size",
        description: None,
        kind: Kind::Number {
            get: |c| format!("{}", c.terminal.font_size),
            step: |c, step| {
                c.terminal.font_size =
                    (c.terminal.font_size + if step < 0 { -1.0 } else { 1.0 }).clamp(6.0, 48.0)
            },
        },
    },
    toggle(
        "Enable font ligatures",
        None,
        |c| c.terminal.ligatures,
        |c, on| c.terminal.ligatures = on,
    ),
    Field {
        title: "Normal font weight",
        description: None,
        kind: Kind::Number {
            get: |c| c.terminal.font_weight.to_string(),
            step: |c, step| c.terminal.font_weight = weight_step(c.terminal.font_weight, step),
        },
    },
    Field {
        title: "Bold font weight",
        description: None,
        kind: Kind::Number {
            get: |c| c.terminal.font_weight_bold.to_string(),
            step: |c, step| {
                c.terminal.font_weight_bold = weight_step(c.terminal.font_weight_bold, step);
            },
        },
    },
    Field {
        title: "Cursor shape",
        description: None,
        kind: Kind::Radio {
            options: &["\u{2588}", "|", "\u{2581}"],
            get: |c| {
                CURSORS
                    .iter()
                    .position(|v| *v == c.terminal.cursor)
                    .unwrap_or(0)
            },
            set: |c, index| c.terminal.cursor = CURSORS[index.min(2)],
        },
    },
    toggle(
        "Blink cursor",
        None,
        |c| c.terminal.cursor_blink,
        |c, on| c.terminal.cursor_blink = on,
    ),
    unsupported(
        "Terminal background",
        Some("The background always comes from the color scheme"),
        Unsupported::Never,
    ),
    CONTRAST,
    Field {
        title: "Fallback font",
        description: Some(
            "A second font family used to display characters missing in the main font",
        ),
        kind: Kind::Picker {
            picker: Picker::FallbackFont,
            get: |c| {
                c.terminal
                    .fallback_font
                    .clone()
                    .unwrap_or_else(|| "None".to_owned())
            },
        },
    },
    Field {
        title: "Line padding",
        description: Some("Additional space between lines"),
        kind: Kind::Number {
            get: |c| format!("{}", c.terminal.line_padding),
            step: |c, step| {
                c.terminal.line_padding =
                    (c.terminal.line_padding + if step < 0 { -1.0 } else { 1.0 }).clamp(0.0, 20.0);
            },
        },
    },
    // Tabby sets this margin through Spaciness; DuskTerm gives it its own row, in pixels.
    Field {
        title: "Padding",
        description: Some("Space between the terminal text and the edges of the pane"),
        kind: Kind::Number {
            get: |c| decimal(c.terminal.padding),
            step: |c, step| c.terminal.padding = stepped(c.terminal.padding, step, 1.0, 0.0, 40.0),
        },
    },
    unsupported("Custom CSS", None, Unsupported::Never),
];

/// Tabby's weight inputs: 100 to 900 in steps of 100.
fn weight_step(weight: u16, step: i32) -> u16 {
    if step < 0 {
        weight.saturating_sub(100).max(100)
    } else {
        (weight + 100).min(900)
    }
}

const LINK_KEYS: [LinkModifier; 5] = [
    LinkModifier::None,
    LinkModifier::Ctrl,
    LinkModifier::Alt,
    LinkModifier::Shift,
    LinkModifier::Meta,
];

const BELLS: [Bell; 3] = [Bell::Off, Bell::Visual, Bell::Notify];

const DOCKS: [Dock; 5] = [Dock::Off, Dock::Top, Dock::Left, Dock::Right, Dock::Bottom];

const TERMINAL: &[Field] = &[
    heading("Rendering"),
    unsupported(
        "Frontend",
        Some("DuskTerm has one GPU renderer"),
        Unsupported::Never,
    ),
    Field {
        title: "Scrollback",
        description: Some("Maximum number of lines of terminal output kept in memory"),
        kind: Kind::Number {
            get: |c| c.terminal.scrollback.to_string(),
            step: |c, step| {
                c.terminal.scrollback = if step < 0 {
                    c.terminal.scrollback.saturating_sub(1000).max(1000)
                } else {
                    (c.terminal.scrollback + 1000).min(200_000)
                };
            },
        },
    },
    toggle(
        "Draw bold text in bright colors",
        None,
        |c| c.terminal.bold_is_bright,
        |c, on| c.terminal.bold_is_bright = on,
    ),
    unsupported(
        "Sixel graphics support (experimental)",
        None,
        Unsupported::NotYet,
    ),
    heading("Keyboard"),
    toggle(
        "Scroll on input",
        Some("Scrolls the terminal to the bottom on user input"),
        |c| c.terminal.scroll_on_input,
        |c, on| c.terminal.scroll_on_input = on,
    ),
    heading("Mouse"),
    Field {
        title: "Right click",
        description: None,
        kind: Kind::Choice {
            options: &["Context menu", "Paste", "Off"],
            get: |c| {
                RIGHT_CLICK
                    .iter()
                    .position(|v| *v == c.terminal.right_click)
                    .unwrap_or(0)
            },
            set: |c, index| c.terminal.right_click = RIGHT_CLICK[index.min(2)],
        },
    },
    toggle(
        "Paste on middle-click",
        None,
        |c| c.terminal.paste_on_middle_click,
        |c, on| c.terminal.paste_on_middle_click = on,
    ),
    Field {
        title: "Word separators",
        description: Some("Double-click selection stops at these characters"),
        kind: Kind::Picker {
            picker: Picker::WordSeparators,
            get: |c| c.terminal.word_separator.clone(),
        },
    },
    Field {
        title: "Require a key to click links",
        description: Some("When enabled, links are only clickable while holding this key"),
        kind: Kind::Choice {
            options: &["No modifier", "Ctrl", "Alt", "Shift", "Meta"],
            get: |c| {
                LINK_KEYS
                    .iter()
                    .position(|v| *v == c.terminal.link_modifier)
                    .unwrap_or(0)
            },
            set: |c, index| c.terminal.link_modifier = LINK_KEYS[index.min(4)],
        },
    },
    heading("Clipboard"),
    toggle(
        "Copy on select",
        None,
        |c| c.terminal.copy_on_select,
        |c, on| c.terminal.copy_on_select = on,
    ),
    unsupported(
        "Copy with formatting",
        Some("The clipboard receives plain text only"),
        Unsupported::NotYet,
    ),
    toggle(
        "Bracketed paste (requires shell support)",
        Some("Prevents accidental execution of pasted commands"),
        |c| c.terminal.bracketed_paste,
        |c, on| c.terminal.bracketed_paste = on,
    ),
    toggle(
        "Warn on multi-line paste",
        Some("Show a confirmation box when pasting multiple lines"),
        |c| c.terminal.warn_on_multiline_paste,
        |c, on| c.terminal.warn_on_multiline_paste = on,
    ),
    toggle(
        "Replace line breaks with spaces",
        Some("Replaces line breaks with spaces when pasting multiple lines"),
        |c| c.terminal.replace_line_breaks_on_paste,
        |c, on| c.terminal.replace_line_breaks_on_paste = on,
    ),
    toggle(
        "Trim whitespace and newlines",
        Some("Removes whitespace and newlines around the pasted text"),
        |c| c.terminal.trim_whitespace_on_paste,
        |c, on| c.terminal.trim_whitespace_on_paste = on,
    ),
    heading("Sound"),
    Field {
        title: "Terminal bell",
        description: None,
        kind: Kind::Radio {
            options: &["Off", "Visual", "Notification"],
            get: |c| {
                BELLS
                    .iter()
                    .position(|v| *v == c.terminal.bell)
                    .unwrap_or(0)
            },
            set: |c, index| c.terminal.bell = BELLS[index.min(2)],
        },
    },
    unsupported(
        "Flash taskbar",
        Some("Flashes the taskbar icon when the terminal bell rings"),
        Unsupported::NotYet,
    ),
    heading("Startup"),
    toggle(
        "Auto-open a terminal on app start",
        None,
        |c| c.terminal.auto_open,
        |c, on| c.terminal.auto_open = on,
    ),
    toggle(
        "Restore terminal tabs on app start",
        None,
        |c| c.general.recover_tabs,
        |c, on| c.general.recover_tabs = on,
    ),
    heading("DuskTerm"),
    toggle(
        "Shell integration",
        Some("Reports the directory and command marks of new panes"),
        |c| c.terminal.shell_integration,
        |c, on| c.terminal.shell_integration = on,
    ),
];

const SSH: &[Field] = &[
    toggle(
        "Warn when closing active connections",
        None,
        |c| c.ssh.warn_on_close,
        |c, on| c.ssh.warn_on_close = on,
    ),
    toggle(
        "Verify host keys when connecting",
        None,
        |c| c.ssh.verify_host_keys,
        |c, on| c.ssh.verify_host_keys = on,
    ),
    unsupported(
        "WinSCP path",
        Some("Windows only"),
        Unsupported::OtherPlatform(Platform::Windows),
    ),
    #[cfg(windows)]
    Field {
        title: "Agent type",
        description: Some("Forces a specific SSH agent connection type."),
        kind: Kind::Choice {
            options: &["Automatic", "Pageant", "Named pipe"],
            get: |c| {
                AGENT_TYPES
                    .iter()
                    .position(|v| *v == c.ssh.agent_type)
                    .unwrap_or(0)
            },
            set: |c, index| c.ssh.agent_type = AGENT_TYPES[index.min(2)],
        },
    },
    #[cfg(windows)]
    Field {
        title: "Agent pipe path",
        description: Some("Sets the SSH agent's named pipe path."),
        kind: Kind::Picker {
            picker: Picker::AgentPipePath,
            get: |c| {
                c.ssh.agent_path.clone().unwrap_or_else(|| {
                    format!(
                        r"{}: \\.\pipe\openssh-ssh-agent",
                        dt_core::i18n::tr("Default")
                    )
                })
            },
        },
    },
    unsupported("Override X11 display", None, Unsupported::NotYet),
];

/// Tabby's Config sync page, with a private GitHub Gist in place of Tabby Web.
#[cfg(feature = "sync")]
const CONFIG_SYNC: &[Field] = &[
    Field {
        title: "Gist",
        description: Some("A private Gist holds the encrypted settings; empty creates one"),
        kind: Kind::Picker {
            picker: Picker::SyncGist,
            get: |c| {
                let id = crate::sync_ui::gist_id(c);
                if id.is_empty() {
                    "New private Gist".to_owned()
                } else {
                    id
                }
            },
        },
    },
    Field {
        title: "Secret sync token",
        description: Some("A GitHub token with the gist scope"),
        kind: Kind::Picker {
            picker: Picker::SyncToken,
            get: |_| "Set...".to_owned(),
        },
    },
    Field {
        title: "Sync passphrase",
        description: Some(
            "Encrypts the settings before they leave this device; the same on every device",
        ),
        kind: Kind::Picker {
            picker: Picker::SyncPassphrase,
            get: |_| "Set...".to_owned(),
        },
    },
    Field {
        title: "Sync now",
        description: None,
        kind: Kind::Picker {
            picker: Picker::SyncNow,
            get: |_| "Sync".to_owned(),
        },
    },
    Field {
        title: "Restore a snapshot",
        description: Some("The settings are saved before every download, newest first"),
        kind: Kind::Picker {
            picker: Picker::SyncRestore,
            get: |_| "Restore".to_owned(),
        },
    },
    toggle(
        "Sync automatically",
        Some("Syncs at start and a few seconds after settings change"),
        |c| crate::sync_ui::flag(c, "auto", false),
        |c, on| crate::sync_ui::set_value(c, "auto", toml::Value::Boolean(on)),
    ),
    heading("Advanced"),
    toggle(
        "Sync hotkeys",
        None,
        |c| crate::sync_ui::flag(c, "hotkeys", true),
        |c, on| crate::sync_ui::set_value(c, "hotkeys", toml::Value::Boolean(on)),
    ),
    toggle(
        "Sync window settings",
        None,
        |c| crate::sync_ui::flag(c, "settings", true),
        |c, on| crate::sync_ui::set_value(c, "settings", toml::Value::Boolean(on)),
    ),
    unsupported(
        "Sync Vault",
        Some("The vault stays on this device"),
        Unsupported::NotYet,
    ),
];

/// Tabby's Config sync page without the sync feature.
#[cfg(not(feature = "sync"))]
const CONFIG_SYNC: &[Field] = &[
    unsupported(
        "Sync host",
        Some("DuskTerm syncs through a private GitHub Gist"),
        Unsupported::Never,
    ),
    unsupported(
        "Secret sync token",
        Some("A GitHub token with the gist scope"),
        Unsupported::NotYet,
    ),
    unsupported("Configs", None, Unsupported::NotYet),
    unsupported(
        "Sync automatically",
        Some("Automatically upload changes and check for updates every minute"),
        Unsupported::NotYet,
    ),
    heading("Advanced"),
    unsupported("Sync hotkeys", None, Unsupported::NotYet),
    unsupported("Sync window settings", None, Unsupported::NotYet),
    unsupported("Sync Vault", None, Unsupported::NotYet),
];

/// `DuskTerm`'s AI assistant page.
#[cfg(feature = "ai")]
const AI: &[Field] = &[
    Field {
        title: "Provider",
        description: None,
        kind: Kind::Choice {
            options: &["Anthropic", "OpenAI or compatible", "Google Gemini"],
            get: crate::ai::provider_index,
            set: |c, index| {
                let (_, id, _) = crate::ai::PROVIDERS[index.min(2)];
                if crate::ai::provider_index(c) != index.min(2) {
                    crate::ai::set_text(c, "model", "");
                    crate::ai::set_text(c, "base_url", "");
                }
                crate::ai::set_text(c, "provider", id);
            },
        },
    },
    Field {
        title: "Base URL",
        description: Some("For OpenAI-compatible servers such as Ollama, LM Studio or OpenRouter"),
        kind: Kind::Picker {
            picker: Picker::AiBaseUrl,
            get: |c| {
                let base = crate::ai::AiSettings::read(c).base_url;
                if base.is_empty() {
                    "Default".to_owned()
                } else {
                    base
                }
            },
        },
    },
    Field {
        title: "Model",
        description: None,
        kind: Kind::Picker {
            picker: Picker::AiModel,
            get: |c| {
                let model = crate::ai::AiSettings::read(c).model;
                if model.is_empty() {
                    "Choose a model".to_owned()
                } else {
                    model
                }
            },
        },
    },
    Field {
        title: "API key",
        description: Some("Stored in the vault when it is set up, else in the system keychain"),
        kind: Kind::Picker {
            picker: Picker::AiKey,
            get: |_| "Set...".to_owned(),
        },
    },
    Field {
        title: "Approval",
        description: Some("Commands and keys always need approval on hosts marked as production"),
        kind: Kind::Choice {
            options: &["Ask every time", "Allowlist", "Automatic with blocklist"],
            get: crate::ai::mode_index,
            set: |c, index| {
                let (_, id, _) = crate::ai::MODES[index.min(2)];
                crate::ai::set_text(c, "approval", id);
            },
        },
    },
];

const SHELL: &[Field] = &[unsupported(
    "Use bundled ConPTY",
    Some("Windows only. DuskTerm uses the system ConPTY"),
    Unsupported::OtherPlatform(Platform::Windows),
)];

const PANE_HEADERS: [PaneHeader; 3] = [PaneHeader::Split, PaneHeader::Always, PaneHeader::Never];

const FRAMES: [WindowFrame; 3] = [WindowFrame::Native, WindowFrame::Thin, WindowFrame::Full];

/// Which theme setting a theme dropdown edits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeSlot {
    /// Tabby's Theme dropdown: `appearance.theme`.
    Main,
    /// The theme on a dark system under "Follow the system theme".
    Dark,
    /// The theme on a light system under "Follow the system theme".
    Light,
}

/// The "Follow" entries a dropdown lists before the fixed themes: Tabby's one theme and
/// "Follow the system theme" in the Theme dropdown, none in the two system slots.
fn follow_entries(slot: ThemeSlot) -> &'static [&'static str] {
    match slot {
        ThemeSlot::Main => &[dt_config::FOLLOW_SCHEME, dt_config::FOLLOW_SYSTEM],
        ThemeSlot::Dark | ThemeSlot::Light => &[],
    }
}

/// A theme dropdown: the "Follow" entries of the slot, then `DuskTerm`'s fixed themes, then the
/// custom theme files by name. A custom theme named as a built-in one replaces it, so every name
/// is listed once.
pub fn ui_theme_options(slot: ThemeSlot, custom: &[String]) -> Vec<&str> {
    let builtin = dt_core::theme::builtin_ui_themes();
    let mut options = follow_entries(slot).to_vec();
    options.extend(builtin.iter().map(|theme| theme.name.as_str()));
    for name in custom {
        if !options.contains(&name.as_str()) {
            options.push(name);
        }
    }
    options
}

/// How many entries of [`ui_theme_options`] are `DuskTerm`'s own, translated in the dropdown.
pub fn builtin_ui_theme_count(slot: ThemeSlot) -> usize {
    follow_entries(slot).len() + dt_core::theme::builtin_ui_themes().len()
}

fn slot_value(config: &Config, slot: ThemeSlot) -> &str {
    match slot {
        ThemeSlot::Main => &config.appearance.theme,
        ThemeSlot::Dark => &config.appearance.dark_theme,
        ThemeSlot::Light => &config.appearance.light_theme,
    }
}

/// The chosen entry of [`ui_theme_options`]. A theme that is gone shows what the slot falls back
/// to: the first entry in the Theme dropdown, the default dark or light theme in the two slots.
pub fn ui_theme_index(config: &Config, slot: ThemeSlot, options: &[&str]) -> usize {
    let fallback = match slot {
        ThemeSlot::Main => None,
        ThemeSlot::Dark => Some(dt_config::DEFAULT_UI_THEME),
        ThemeSlot::Light => Some(dt_config::DEFAULT_LIGHT_UI_THEME),
    };
    let value = slot_value(config, slot);
    options
        .iter()
        .position(|name| *name == value)
        .or_else(|| fallback.and_then(|name| options.iter().position(|option| *option == name)))
        .unwrap_or(0)
}

/// Chooses entry `index` of [`ui_theme_options`].
pub fn set_ui_theme(config: &mut Config, slot: ThemeSlot, options: &[&str], index: usize) {
    if let Some(name) = options.get(index.min(options.len().saturating_sub(1))) {
        let target = match slot {
            ThemeSlot::Main => &mut config.appearance.theme,
            ThemeSlot::Dark => &mut config.appearance.dark_theme,
            ThemeSlot::Light => &mut config.appearance.light_theme,
        };
        (*name).clone_into(target);
    }
}

/// The two rows under Theme while it follows the system.
const SYSTEM_THEMES: &[Field] = &[
    Field {
        title: "Dark theme",
        description: Some("Used when the system is dark"),
        kind: Kind::UiTheme(ThemeSlot::Dark),
    },
    Field {
        title: "Light theme",
        description: Some("Used when the system is light"),
        kind: Kind::UiTheme(ThemeSlot::Light),
    },
];

/// The Window page: with "Follow the system theme", the dark and light themes under Theme.
#[must_use]
pub fn window_fields(config: &Config) -> &'static [Field] {
    static FOLLOWING: std::sync::OnceLock<&'static [Field]> = std::sync::OnceLock::new();
    let base = fields(Section::Window);
    if config.appearance.theme != dt_config::FOLLOW_SYSTEM {
        return base;
    }
    FOLLOWING.get_or_init(|| {
        let at = base
            .iter()
            .position(|field| field.title == "Theme")
            .map_or(0, |index| index + 1);
        let mut page = base[..at].to_vec();
        page.extend_from_slice(SYSTEM_THEMES);
        page.extend_from_slice(&base[at..]);
        Box::leak(page.into_boxed_slice())
    })
}

const WINDOW: &[Field] = &[
    Field {
        title: "Theme",
        description: None,
        kind: Kind::UiTheme(ThemeSlot::Main),
    },
    Field {
        title: "Custom theme",
        description: Some("Make your own theme from any theme and choose its colors"),
        kind: Kind::Picker {
            picker: Picker::ThemeEditor,
            get: |_| dt_core::i18n::tr("Customize…").to_owned(),
        },
    },
    Field {
        title: "Spaciness",
        description: Some("Controls the amount of space between elements"),
        kind: Kind::Number {
            get: |c| decimal(c.appearance.spaciness),
            step: |c, step| {
                c.appearance.spaciness = stepped(c.appearance.spaciness, step, 0.1, 0.6, 1.4);
            },
        },
    },
    toggle(
        "Acrylic background",
        Some("Gives the window a blurred transparent background"),
        |c| c.appearance.blur,
        |c, on| c.appearance.blur = on,
    ),
    Field {
        title: "Opacity",
        description: None,
        kind: Kind::Number {
            get: |c| decimal(c.appearance.opacity),
            step: |c, step| {
                c.appearance.opacity = stepped(c.appearance.opacity, step, 0.05, 0.1, 1.0);
            },
        },
    },
    Field {
        title: "Window frame",
        description: Some("Whether a custom window or an OS native window should be used"),
        kind: Kind::Radio {
            options: &["Native", "Thin", "Full"],
            get: |c| {
                FRAMES
                    .iter()
                    .position(|v| *v == c.appearance.frame)
                    .unwrap_or(1)
            },
            set: |c, index| c.appearance.frame = FRAMES[index.min(2)],
        },
    },
    unsupported("Hide tray icon", None, Unsupported::NotYet),
    unsupported(
        "Show profile sidebar",
        Some("Displays a full tree of profiles in the sidebar."),
        Unsupported::NotYet,
    ),
    heading("Docking"),
    Field {
        title: "Dock the terminal",
        description: Some("Snaps the window to a side of the screen"),
        kind: Kind::Radio {
            options: &["Off", "Top", "Left", "Right", "Bottom"],
            get: |c| {
                DOCKS
                    .iter()
                    .position(|v| *v == c.appearance.dock)
                    .unwrap_or(0)
            },
            set: |c, index| c.appearance.dock = DOCKS[index.min(4)],
        },
    },
    toggle(
        "Dock always on top",
        Some("Keep docked terminal always on top"),
        |c| c.appearance.dock_always_on_top,
        |c, on| c.appearance.dock_always_on_top = on,
    ),
    Field {
        title: "Docked terminal size",
        description: Some("Window dimension away from the edge"),
        kind: Kind::Number {
            get: |c| decimal(c.appearance.dock_fill),
            step: |c, step| {
                c.appearance.dock_fill = stepped(c.appearance.dock_fill, step, 0.05, 0.05, 1.0);
            },
        },
    },
    Field {
        title: "Docked terminal space",
        description: Some("Window dimension along the edge"),
        kind: Kind::Number {
            get: |c| decimal(c.appearance.dock_space),
            step: |c, step| {
                c.appearance.dock_space = stepped(c.appearance.dock_space, step, 0.05, 0.2, 1.0);
            },
        },
    },
    heading("Tabs"),
    Field {
        title: "Tabs location",
        description: None,
        kind: Kind::Radio {
            options: &["Top", "Bottom", "Left", "Right"],
            get: |c| {
                TABS.iter()
                    .position(|v| *v == c.appearance.tabs_location)
                    .unwrap_or(0)
            },
            set: |c, index| c.appearance.tabs_location = TABS[index.min(3)],
        },
    },
    Field {
        title: "Tabs width",
        description: None,
        kind: Kind::Radio {
            options: &["Dynamic", "Fixed"],
            get: |c| usize::from(!c.appearance.flex_tabs),
            set: |c, index| c.appearance.flex_tabs = index == 0,
        },
    },
    toggle(
        "Show tabs in fullscreen mode",
        None,
        |c| c.appearance.tabs_in_fullscreen,
        |c, on| c.appearance.tabs_in_fullscreen = on,
    ),
    toggle(
        "Hide tab index",
        None,
        |c| c.terminal.hide_tab_index,
        |c, on| c.terminal.hide_tab_index = on,
    ),
    toggle(
        "Show profile icon on tab",
        None,
        |c| c.terminal.show_tab_profile_icon,
        |c, on| c.terminal.show_tab_profile_icon = on,
    ),
    toggle(
        "Hide tab options button",
        None,
        |c| c.terminal.hide_tab_options_button,
        |c, on| c.terminal.hide_tab_options_button = on,
    ),
    toggle(
        "Hide tab close button",
        None,
        |c| c.terminal.hide_close_button,
        |c, on| c.terminal.hide_close_button = on,
    ),
    toggle(
        "Close the window after closing the last tab",
        None,
        |c| c.appearance.last_tab_closes_window,
        |c, on| c.appearance.last_tab_closes_window = on,
    ),
    heading("Panes"),
    Field {
        title: "Pane resize step",
        description: Some("For keyboard shortcuts"),
        kind: Kind::Number {
            get: |c| decimal(c.terminal.pane_resize_step),
            step: |c, step| {
                c.terminal.pane_resize_step =
                    stepped(c.terminal.pane_resize_step, step, 0.05, 0.1, 0.9);
            },
        },
    },
    toggle(
        "Focus follows mouse",
        Some("Moving the mouse over an inactive pane will cause it to activate"),
        |c| c.terminal.focus_follows_mouse,
        |c, on| c.terminal.focus_follows_mouse = on,
    ),
    Field {
        title: "Pane header bar",
        description: Some("A bar on top of each pane to split, maximize and close it"),
        kind: Kind::Radio {
            options: &["Only when split", "Always", "Never"],
            get: |c| {
                PANE_HEADERS
                    .iter()
                    .position(|v| *v == c.terminal.pane_header)
                    .unwrap_or(0)
            },
            set: |c, index| c.terminal.pane_header = PANE_HEADERS[index.min(2)],
        },
    },
    heading("Hacks"),
    unsupported(
        "Disable GPU acceleration",
        Some("Tick this if you're experiencing aliasing, ghosting or other visual issues"),
        Unsupported::NotYet,
    ),
];

const SCHEME_MODES: [SchemeMode; 3] = [SchemeMode::Auto, SchemeMode::Dark, SchemeMode::Light];

/// The rows above the scheme lists of the Color scheme page.
pub const COLOR_SCHEME: &[Field] = &[
    Field {
        title: "Switch color scheme",
        description: None,
        kind: Kind::Radio {
            options: &["From system", "Always dark", "Always light"],
            get: |c| {
                SCHEME_MODES
                    .iter()
                    .position(|v| *v == c.appearance.color_scheme_mode)
                    .unwrap_or(1)
            },
            set: |c, index| c.appearance.color_scheme_mode = SCHEME_MODES[index.min(2)],
        },
    },
    toggle(
        "Generate 256-color palette",
        Some("Generate extended 256-color palette from your base 16 colors"),
        |c| c.terminal.palette_generate,
        |c, on| c.terminal.palette_generate = on,
    ),
    toggle(
        "Harmonious palette",
        Some(
            "Whether to invert generated light theme colors. This helps give the 256-color palette more semantic meaning.",
        ),
        |c| c.terminal.palette_harmonious,
        |c, on| c.terminal.palette_harmonious = on,
    ),
];

/// The Advanced tab of Profiles & connections.
pub const PROFILES_ADVANCED: &[Field] = &[
    Field {
        title: "Show recent profiles in selector",
        description: Some("Set to 0 to disable recent profiles"),
        kind: Kind::Number {
            get: |c| c.terminal.show_recent_profiles.to_string(),
            step: |c, step| {
                c.terminal.show_recent_profiles = if step < 0 {
                    c.terminal.show_recent_profiles.saturating_sub(1)
                } else {
                    (c.terminal.show_recent_profiles + 1).min(20)
                };
            },
        },
    },
    toggle(
        "Show built-in profiles in selector",
        Some("If disabled, only custom profiles will show up in the profile selector"),
        |c| c.terminal.show_builtin_profiles,
        |c, on| c.terminal.show_builtin_profiles = on,
    ),
    Field {
        title: "Default \"Connect to\" type",
        description: Some(
            "Default connection type used by quick connect feature (ex. SSH, Telnet)",
        ),
        kind: Kind::Choice {
            options: &["SSH", "Telnet"],
            get: |c| usize::from(c.default_quick_connect == "telnet"),
            set: |c, index| {
                if index == 1 { "telnet" } else { "ssh" }.clone_into(&mut c.default_quick_connect);
            },
        },
    },
    Field {
        title: "Default profile settings",
        description: Some("These apply to all profiles of a given type"),
        kind: Kind::Unsupported(Unsupported::NotYet),
    },
];

/// The `title-control` module's settings: words cut from the start or the end of tab titles,
/// and a maximum length.
const TITLE_CONTROL: &[Field] = &[
    Field {
        title: "Remove prefix",
        description: Some("Comma-separated; the first one a title starts with is removed"),
        kind: Kind::Picker {
            picker: Picker::TitlePrefix,
            get: |c| module_list(c, "title-control", "remove_prefix").join(", "),
        },
    },
    Field {
        title: "Remove suffix",
        description: Some("Comma-separated; the first one a title ends with is removed"),
        kind: Kind::Picker {
            picker: Picker::TitleSuffix,
            get: |c| module_list(c, "title-control", "remove_suffix").join(", "),
        },
    },
    Field {
        title: "Maximum length",
        description: Some("Longer titles end with an ellipsis; 0 keeps them whole"),
        kind: Kind::Number {
            get: |c| title_max_length(c).to_string(),
            step: |c, step| {
                let next = title_max_length(c).saturating_add_signed(i64::from(step) * 5);
                set_module_value(
                    c,
                    "title-control",
                    "max_length",
                    toml::Value::Integer(i64::try_from(next).unwrap_or(0)),
                );
            },
        },
    },
];

/// The `save-output` module's settings: where logs go, and whether every new tab is logged.
const SAVE_OUTPUT: &[Field] = &[
    Field {
        title: "Log folder",
        description: Some("Empty uses the logs folder in DuskTerm's data folder"),
        kind: Kind::Picker {
            picker: Picker::LogDir,
            get: |c| {
                c.module_settings
                    .get("save-output")
                    .and_then(|table| table.get("log_dir"))
                    .and_then(toml::Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            },
        },
    },
    toggle(
        "Log every new tab",
        Some("Starts logging when a tab opens"),
        |c| {
            c.module_settings
                .get("save-output")
                .and_then(|table| table.get("auto_log"))
                .and_then(toml::Value::as_bool)
                .unwrap_or(false)
        },
        |c, value| set_module_value(c, "save-output", "auto_log", toml::Value::Boolean(value)),
    ),
];

/// The `stats` module's settings: the bar's side, its refresh interval and what it lists.
#[cfg(feature = "stats")]
const STATS: &[Field] = &[
    toggle(
        "Show stats bar",
        None,
        crate::stats_bar::visible,
        |c, on| {
            if crate::stats_bar::visible(c) != on {
                crate::stats_bar::toggle_visible(c);
            }
        },
    ),
    Field {
        title: "Position",
        description: None,
        kind: Kind::Radio {
            options: &["Top", "Bottom", "Left", "Right"],
            get: |c| {
                const SIDES: [&str; 4] = ["top", "bottom", "left", "right"];
                let side = c
                    .module_settings
                    .get("stats")
                    .and_then(|table| table.get("side"))
                    .and_then(toml::Value::as_str)
                    .unwrap_or("bottom");
                SIDES.iter().position(|v| *v == side).unwrap_or(1)
            },
            set: |c, index| {
                const SIDES: [&str; 4] = ["top", "bottom", "left", "right"];
                set_module_value(c, "stats", "side", SIDES[index.min(3)].into());
            },
        },
    },
    Field {
        title: "Refresh interval",
        description: Some("Seconds between samples"),
        kind: Kind::Number {
            get: |c| stats_interval(c).to_string(),
            step: |c, step| {
                let next = (i64::from(stats_interval(c)) + i64::from(step)).clamp(1, 60);
                set_module_value(c, "stats", "interval_s", toml::Value::Integer(next));
            },
        },
    },
    Field {
        title: "Bar items",
        description: Some(
            "Drag metrics into the preview; click an item to change it. Keyboard: Tab, arrows to reorder, Enter to edit, Delete to remove",
        ),
        kind: Kind::Picker {
            picker: Picker::StatsBar,
            get: |_| dt_core::i18n::tr("Edit").to_owned(),
        },
    },
    Field {
        title: "Reset to default",
        description: Some("CPU, memory, disk and network as numbers"),
        kind: Kind::Picker {
            picker: Picker::StatsReset,
            get: |_| dt_core::i18n::tr("Reset").to_owned(),
        },
    },
];

/// The AI harnesses page: one row per harness, in `dt_mod_harness::ALL` order.
#[cfg(feature = "harness")]
const HARNESSES: &[Field] = &[
    harness_row("Claude Code", 0),
    harness_row("Codex", 1),
    harness_row("OpenCode", 2),
    harness_row("Gemini CLI", 3),
    harness_row("pi", 4),
    harness_row("DeepSeek Harness", 5),
];

#[cfg(feature = "harness")]
const fn harness_row(title: &'static str, index: u8) -> Field {
    Field {
        title,
        description: None,
        kind: Kind::Picker {
            picker: Picker::Harness(index),
            get: |_| dt_core::i18n::tr("Actions").to_owned(),
        },
    }
}

#[cfg(feature = "stats")]
fn stats_interval(config: &Config) -> u32 {
    crate::stats_bar::BarSettings::from_table(config.module_settings.get("stats")).interval_s
}

/// The `background` module's settings: the image file and its opacity.
const BACKGROUND: &[Field] = &[
    Field {
        title: "Image",
        description: Some("A PNG, JPEG or WebP file"),
        kind: Kind::Picker {
            picker: Picker::BackgroundImage,
            get: |c| {
                c.module_settings
                    .get("background")
                    .and_then(|table| table.get("image"))
                    .and_then(toml::Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            },
        },
    },
    Field {
        title: "Opacity",
        description: Some("How much of the image shows through, in percent"),
        kind: Kind::Number {
            get: |c| background_percent(c).to_string(),
            step: |c, step| {
                let next = (background_percent(c) + step * 5).clamp(0, 100);
                set_module_value(
                    c,
                    "background",
                    "opacity",
                    toml::Value::Float(f64::from(next) / 100.0),
                );
            },
        },
    },
];

fn background_percent(config: &Config) -> i32 {
    let opacity = config
        .module_settings
        .get("background")
        .and_then(|table| table.get("opacity"))
        .and_then(toml::Value::as_float)
        .unwrap_or(0.25);
    #[allow(clippy::cast_possible_truncation, reason = "a percentage")]
    let percent = (opacity * 100.0).round() as i32;
    percent
}

/// A list of strings in `[module_settings.<module>]`.
pub fn module_list(config: &Config, module: &str, key: &str) -> Vec<String> {
    config
        .module_settings
        .get(module)
        .and_then(|table| table.get(key))
        .and_then(toml::Value::as_array)
        .map_or_else(Vec::new, |items| {
            items
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

/// Sets one value in `[module_settings.<module>]`.
pub fn set_module_value(config: &mut Config, module: &str, key: &str, value: toml::Value) {
    config
        .module_settings
        .entry(module.to_owned())
        .or_default()
        .insert(key.to_owned(), value);
}

fn title_max_length(config: &Config) -> u64 {
    config
        .module_settings
        .get("title-control")
        .and_then(|table| table.get("max_length"))
        .and_then(toml::Value::as_integer)
        .and_then(|value| u64::try_from(value).ok())
        .unwrap_or(0)
}

/// The rows of a page in the order they are listed, before the platform filter.
const fn page_rows(section: Section) -> &'static [Field] {
    match section {
        Section::Application => APPLICATION,
        Section::Appearance => APPEARANCE,
        Section::Terminal => TERMINAL,
        Section::Window => WINDOW,
        Section::ColorScheme => COLOR_SCHEME,
        Section::Ssh => SSH,
        Section::ConfigSync => CONFIG_SYNC,
        #[cfg(feature = "ai")]
        Section::Ai => AI,
        Section::Shell => SHELL,
        Section::TitleControl => TITLE_CONTROL,
        Section::Background => BACKGROUND,
        Section::SaveOutput => SAVE_OUTPUT,
        #[cfg(feature = "stats")]
        Section::Stats => STATS,
        #[cfg(feature = "harness")]
        Section::Harnesses => HARNESSES,
        _ => &[],
    }
}

/// The rows of a page shown on this platform: rows that cannot apply are not listed, so the
/// keyboard, the search and the settings dump never see them. A page with nothing to filter
/// is returned as it is; the others are filtered once and kept.
#[must_use]
pub fn fields(section: Section) -> &'static [Field] {
    static FILTERED: std::sync::Mutex<Vec<(Section, &'static [Field])>> =
        std::sync::Mutex::new(Vec::new());
    let rows = page_rows(section);
    let platform = Platform::current();
    if rows.iter().all(|row| shown(row, platform)) {
        return rows;
    }
    let Ok(mut kept) = FILTERED.lock() else {
        return rows;
    };
    if let Some((_, page)) = kept.iter().find(|(known, _)| *known == section) {
        return page;
    }
    let page: &'static [Field] = Box::leak(
        rows.iter()
            .filter(|row| shown(row, platform))
            .copied()
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    kept.push((section, page));
    page
}

/// The next keyboard row from `row`, skipping headings; `offset` rows come before the fields.
#[must_use]
pub fn step_row(fields: &[Field], offset: usize, row: usize, forward: bool) -> usize {
    let count = offset + fields.len();
    if count == 0 {
        return 0;
    }
    let mut next = row;
    for _ in 0..count {
        next = if forward {
            (next + 1) % count
        } else {
            (next + count - 1) % count
        };
        let heading = next
            .checked_sub(offset)
            .and_then(|index| fields.get(index))
            .is_some_and(|field| matches!(field.kind, Kind::Heading));
        if !heading {
            return next;
        }
    }
    row
}

/// Keys bound to an action: the user's list, or the defaults.
#[must_use]
pub fn bindings(config: &Config, action: &Action) -> Vec<String> {
    config.hotkeys.get(action.id).map_or_else(
        || action.keys.iter().map(|key| (*key).to_owned()).collect(),
        Clone::clone,
    )
}

/// Keys currently bound to an action.
#[must_use]
pub fn binding_text(config: &Config, action: &Action) -> String {
    let keys = bindings(config, action);
    if keys.is_empty() {
        "None".to_owned()
    } else {
        keys.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(section: Section, title: &str) -> &'static Field {
        fields(section)
            .iter()
            .find(|field| field.title == title)
            .unwrap_or_else(|| panic!("{title} missing"))
    }

    fn every_field() -> Vec<&'static Field> {
        SECTIONS
            .iter()
            .flat_map(|section| fields(*section))
            .chain(COLOR_SCHEME)
            .chain(PROFILES_ADVANCED)
            .collect()
    }

    #[test]
    fn no_web_only_rows() {
        for field in every_field() {
            for web in ["Custom CSS", "Frontend", "Debugging"] {
                assert_ne!(field.title, web);
            }
        }
    }

    #[test]
    fn windows_rows_only_on_windows() {
        let winscp = Field {
            title: "WinSCP path",
            description: None,
            kind: Kind::Unsupported(Unsupported::OtherPlatform(Platform::Windows)),
        };
        assert!(!shown(&winscp, Platform::Linux));
        assert!(shown(&winscp, Platform::Windows));
        let never = unsupported("x", None, Unsupported::Never);
        assert!(!shown(&never, Platform::Windows));
        let not_yet = unsupported("x", None, Unsupported::NotYet);
        assert!(shown(&not_yet, Platform::Linux));
        if !cfg!(windows) {
            assert!(every_field().iter().all(|f| f.title != "WinSCP path"));
        }
    }

    #[test]
    fn every_unsupported_row_is_classified() {
        // Whatever the page lists is either a real control or a `NotYet`/`OtherPlatform` row.
        for field in every_field() {
            if let Kind::Unsupported(class) = field.kind {
                assert_ne!(class, Unsupported::Never, "{}", field.title);
            }
        }
    }

    #[test]
    fn sidebar_order_is_tabbys() {
        let titles: Vec<&str> = SECTIONS.iter().map(|s| s.title()).collect();
        assert_eq!(titles[0], "Application");
        // Tabby ends with Config file; DuskTerm's AI page and the module pages follow it.
        assert_eq!(
            titles[titles.len() - 9..],
            [
                "Config file",
                "AI assistant",
                "Quick commands",
                "Highlight",
                "Title control",
                "Background",
                "Save output",
                "System stats",
                "AI harnesses"
            ]
        );
        let prioritized: Vec<&str> = SECTIONS
            .iter()
            .filter(|s| s.prioritized())
            .map(|s| s.title())
            .collect();
        assert_eq!(
            prioritized,
            ["Appearance", "Profiles & connections", "Terminal"]
        );
        assert_eq!(cfg!(windows), titles.contains(&"Shell"));
    }

    #[test]
    fn module_pages_show_only_while_their_module_is_on() {
        let on = |id: &str| id == "quick-cmds";
        let shown: Vec<&str> = SECTIONS
            .iter()
            .filter(|section| section.shown(on))
            .map(|section| section.title())
            .collect();
        assert!(shown.contains(&"Quick commands"));
        for hidden in [
            "AI assistant",
            "Highlight",
            "Title control",
            "Background",
            "System stats",
            "AI harnesses",
        ] {
            assert!(!shown.contains(&hidden), "{hidden}");
        }
        assert!(shown.contains(&"Plugins"));
    }

    fn titles(section: Section) -> Vec<&'static str> {
        fields(section).iter().map(|field| field.title).collect()
    }

    #[cfg(feature = "updater")]
    #[test]
    fn updates_block_shows_only_with_the_module() {
        let titles: Vec<_> = application_with_updates()
            .iter()
            .map(|field| field.title)
            .collect();
        assert_eq!(
            titles,
            [
                "Application settings",
                "Language",
                "Import from Tabby",
                "Updates",
                "Automatic Updates",
                "Update channel",
                "Check for updates",
                "Accessibility",
                "Enable animations",
                "Minimum contrast ratio"
            ]
        );
        assert!(!self::titles(Section::Application).contains(&"Updates"));
        let mut config = Config::default();
        let Kind::Toggle { get, set } = &application_with_updates()[4].kind else {
            panic!("not a toggle");
        };
        assert!(get(&config), "Automatic Updates is on by default");
        set(&mut config, false);
        assert!(!get(&config));
        assert_eq!(
            config.module_settings["updater"]["check_on_start"],
            toml::Value::Boolean(false)
        );
        assert_eq!(last_check_text(&config), "Never checked");
        set_module_value(
            &mut config,
            "updater",
            "last_check",
            toml::Value::Integer(86_400),
        );
        assert!(
            last_check_text(&config).contains("1970"),
            "{}",
            last_check_text(&config)
        );
    }

    #[cfg(feature = "updater")]
    #[test]
    fn channel_row_reads_and_writes() {
        use dt_mod_updater::{Pre, PreKind, Version};
        let mut config = Config::default();
        let stable = Version::new(0, 1, 0);
        let rc = Version {
            pre: Some(Pre {
                kind: PreKind::Rc,
                n: 1,
            }),
            ..Version::new(0, 2, 0)
        };
        assert_eq!(channel_text(&config, stable), "Stable");
        assert_eq!(channel_text(&config, rc), "Canary");
        set_channel(&mut config, dt_mod_updater::Channel::Stable);
        assert_eq!(
            config.module_settings["updater"]["channel"],
            toml::Value::String("stable".to_owned())
        );
        assert!(channel_description(&config, rc).contains("stays until a stable release is newer"));
        assert!(!channel_description(&config, stable).contains("stays until"));
        set_channel(&mut config, dt_mod_updater::Channel::Canary);
        assert_eq!(channel_text(&config, stable), "Canary");
    }

    #[test]
    fn ssh_page_hidden_when_ssh_off() {
        assert!(!Section::Ssh.shown(|id| id != "ssh"));
        assert!(Section::Ssh.shown(|_| true));
    }

    #[test]
    fn config_sync_page_hidden_when_sync_off() {
        assert!(!Section::ConfigSync.shown(|id| id != "sync"));
        assert!(Section::ConfigSync.shown(|_| true));
    }

    fn titles_of(rows: &[Field]) -> Vec<&'static str> {
        rows.iter().map(|field| field.title).collect()
    }

    #[test]
    fn docking_rows_hidden_when_quake_off() {
        let base = fields(Section::Window);
        let off = titles_of(visible_fields(base, |id| id != "quake"));
        for row in [
            "Docking",
            "Dock the terminal",
            "Dock always on top",
            "Docked terminal size",
        ] {
            assert!(!off.contains(&row), "{row}");
        }
        assert!(off.contains(&"Tabs location"));
        assert_eq!(titles_of(visible_fields(base, |_| true)), titles_of(base));
    }

    #[test]
    fn import_row_hidden_when_tabby_import_off() {
        let base = fields(Section::Application);
        let off = titles_of(visible_fields(base, |id| id != "tabby-import"));
        assert!(!off.contains(&"Import from Tabby"));
        assert!(titles_of(visible_fields(base, |_| true)).contains(&"Import from Tabby"));
    }

    #[test]
    fn pages_follow_tabbys_order() {
        assert_eq!(
            titles(Section::Application),
            [
                "Application settings",
                "Language",
                "Import from Tabby",
                "Accessibility",
                "Enable animations",
                "Minimum contrast ratio"
            ]
        );
        assert_eq!(
            titles(Section::Window),
            [
                "Theme",
                // DuskTerm's theme editor, which Tabby has not.
                "Custom theme",
                "Spaciness",
                "Acrylic background",
                "Opacity",
                "Window frame",
                "Hide tray icon",
                "Show profile sidebar",
                "Docking",
                "Dock the terminal",
                "Dock always on top",
                "Docked terminal size",
                "Docked terminal space",
                "Tabs",
                "Tabs location",
                "Tabs width",
                "Show tabs in fullscreen mode",
                "Hide tab index",
                "Show profile icon on tab",
                "Hide tab options button",
                "Hide tab close button",
                "Close the window after closing the last tab",
                "Panes",
                "Pane resize step",
                "Focus follows mouse",
                "Pane header bar",
                "Hacks",
                "Disable GPU acceleration"
            ]
        );
        assert_eq!(
            titles(Section::Appearance),
            [
                "Terminal font",
                "Interface font",
                "Font size",
                "Enable font ligatures",
                "Normal font weight",
                "Bold font weight",
                "Cursor shape",
                "Blink cursor",
                "Minimum contrast ratio",
                "Fallback font",
                "Line padding",
                "Padding"
            ]
        );
    }

    #[test]
    fn headings_are_skipped_by_the_keyboard() {
        let page = fields(Section::Window);
        let tabs = page.iter().position(|f| f.title == "Tabs").unwrap_or(0);
        assert_eq!(step_row(page, 0, tabs - 1, true), tabs + 1);
        assert_eq!(step_row(page, 0, tabs + 1, false), tabs - 1);
        // Wrapping past the end lands on the first row that is not a heading.
        let app = fields(Section::Application);
        assert_eq!(step_row(app, 0, app.len() - 1, true), 1);
    }

    #[test]
    fn padding_steps_by_pixel_within_bounds() {
        let mut config = Config::default();
        let Kind::Number { step, get } = &field(Section::Appearance, "Padding").kind else {
            panic!("not a number");
        };
        assert_eq!(get(&config), "15");
        step(&mut config, 1);
        assert_eq!(get(&config), "16");
        for _ in 0..40 {
            step(&mut config, 1);
        }
        assert_eq!(get(&config), "40");
        for _ in 0..50 {
            step(&mut config, -1);
        }
        assert_eq!(get(&config), "0");
    }

    #[test]
    fn spaciness_and_weights_step_as_tabby() {
        let mut config = Config::default();
        let Kind::Number { step, get } = &field(Section::Window, "Spaciness").kind else {
            panic!("not a number");
        };
        for _ in 0..10 {
            step(&mut config, 1);
        }
        assert_eq!(get(&config), "1.4");
        let Kind::Number { step, get } = &field(Section::Appearance, "Bold font weight").kind
        else {
            panic!("not a number");
        };
        step(&mut config, -1);
        assert_eq!(get(&config), "600");
        let Kind::Number { step, get } =
            &field(Section::Application, "Minimum contrast ratio").kind
        else {
            panic!("not a number");
        };
        step(&mut config, 1);
        assert_eq!(get(&config), "4.5");
    }

    #[test]
    fn radios_cycle_and_set() {
        let mut config = Config::default();
        let Kind::Radio { get, set, options } = &field(Section::Window, "Window frame").kind else {
            panic!("not a radio");
        };
        assert_eq!(options, &["Native", "Thin", "Full"]);
        assert_eq!(get(&config), 1);
        set(&mut config, 0);
        assert_eq!(config.appearance.frame, dt_config::WindowFrame::Native);
    }

    #[test]
    fn the_pane_header_bar_is_a_radio() {
        let mut config = Config::default();
        let Kind::Radio { get, set, options } = &field(Section::Window, "Pane header bar").kind
        else {
            panic!("not a radio");
        };
        assert_eq!(options, &["Only when split", "Always", "Never"]);
        assert_eq!(get(&config), 0);
        set(&mut config, 1);
        assert_eq!(config.terminal.pane_header, dt_config::PaneHeader::Always);
        set(&mut config, 2);
        assert_eq!(config.terminal.pane_header, dt_config::PaneHeader::Never);
    }

    const BUILTIN_THEMES: [&str; 9] = [
        "Dusk Term",
        "Dusk Raccoon",
        "Light Raccoon",
        "Charcoal",
        "Warm Paper",
        "Deep Raccoon",
        "Shallow Raccoon",
        "Focus Dark",
        "Focus Light",
    ];

    #[test]
    fn theme_dropdown_lists_tabbys_theme_and_the_fixed_ones() {
        let mut config = Config::default();
        assert!(matches!(
            field(Section::Window, "Theme").kind,
            Kind::UiTheme(ThemeSlot::Main)
        ));
        let options = ui_theme_options(ThemeSlot::Main, &[]);
        let mut expected = vec!["Follow the color scheme", "Follow the system theme"];
        expected.extend(BUILTIN_THEMES);
        assert_eq!(options, expected);
        assert_eq!(builtin_ui_theme_count(ThemeSlot::Main), 11);
        let builtin: Vec<&str> = dt_core::theme::builtin_ui_themes()
            .iter()
            .map(|theme| theme.name.as_str())
            .collect();
        assert_eq!(options[2..], builtin[..]);
        // The owner's default (2026-11-27).
        assert_eq!(ui_theme_index(&config, ThemeSlot::Main, &options), 2);
        set_ui_theme(&mut config, ThemeSlot::Main, &options, 4);
        assert_eq!(config.appearance.theme, "Light Raccoon");
        assert_eq!(ui_theme_index(&config, ThemeSlot::Main, &options), 4);
        set_ui_theme(&mut config, ThemeSlot::Main, &options, 0);
        assert_eq!(config.appearance.theme, "Follow the color scheme");
        set_ui_theme(&mut config, ThemeSlot::Main, &options, 1);
        assert_eq!(config.appearance.theme, "Follow the system theme");
    }

    #[test]
    fn theme_is_followed_by_customize() {
        let page = window_fields(&Config::default());
        assert_eq!(page[0].title, "Theme");
        assert_eq!(page[1].title, "Custom theme");
        let Kind::Picker { picker, get } = &page[1].kind else {
            panic!("Custom theme is a button");
        };
        assert_eq!(*picker, Picker::ThemeEditor);
        assert_eq!(get(&Config::default()), "Customize…");
    }

    #[test]
    fn following_the_system_shows_a_dark_and_a_light_theme() {
        let mut config = Config::default();
        assert!(
            !window_fields(&config)
                .iter()
                .any(|f| f.title == "Dark theme")
        );
        dt_config::FOLLOW_SYSTEM.clone_into(&mut config.appearance.theme);
        let titles: Vec<&str> = window_fields(&config).iter().map(|f| f.title).collect();
        assert_eq!(
            titles[..5],
            [
                "Theme",
                "Dark theme",
                "Light theme",
                "Custom theme",
                "Spaciness"
            ]
        );
        // Only fixed themes and custom files: no "Follow" entry in the two slots.
        let custom = ["Forest".to_owned()];
        for slot in [ThemeSlot::Dark, ThemeSlot::Light] {
            let options = ui_theme_options(slot, &custom);
            let mut expected = BUILTIN_THEMES.to_vec();
            expected.push("Forest");
            assert_eq!(options, expected);
            assert_eq!(builtin_ui_theme_count(slot), 9);
        }
        let options = ui_theme_options(ThemeSlot::Dark, &custom);
        assert_eq!(ui_theme_index(&config, ThemeSlot::Dark, &options), 0);
        assert_eq!(ui_theme_index(&config, ThemeSlot::Light, &options), 2);
        set_ui_theme(&mut config, ThemeSlot::Dark, &options, 3);
        assert_eq!(config.appearance.dark_theme, "Charcoal");
        set_ui_theme(&mut config, ThemeSlot::Light, &options, 9);
        assert_eq!(config.appearance.light_theme, "Forest");
        assert_eq!(config.appearance.theme, "Follow the system theme");
        // A file that is gone shows the slot's default.
        let builtin_only = ui_theme_options(ThemeSlot::Light, &[]);
        assert_eq!(ui_theme_index(&config, ThemeSlot::Light, &builtin_only), 2);
    }

    #[test]
    fn theme_dropdown_lists_custom_themes_after_the_builtins() {
        let mut config = Config::default();
        let custom = [
            "Dusk Raccoon".to_owned(),
            "Forest".to_owned(),
            "Follow the color scheme".to_owned(),
            "Ocean".to_owned(),
            "Ocean".to_owned(),
        ];
        let options = ui_theme_options(ThemeSlot::Main, &custom);
        let mut expected = vec!["Follow the color scheme", "Follow the system theme"];
        expected.extend(BUILTIN_THEMES);
        expected.extend(["Forest", "Ocean"]);
        assert_eq!(options, expected);
        set_ui_theme(&mut config, ThemeSlot::Main, &options, 11);
        assert_eq!(config.appearance.theme, "Forest");
        assert_eq!(ui_theme_index(&config, ThemeSlot::Main, &options), 11);
        // The file is gone: the dropdown shows what the theme falls back to.
        let builtin_only = ui_theme_options(ThemeSlot::Main, &[]);
        assert_eq!(ui_theme_index(&config, ThemeSlot::Main, &builtin_only), 0);
    }

    #[test]
    fn choices_set_by_index() {
        let mut config = Config::default();
        let Kind::Radio { get, set, options } = &field(Section::Window, "Tabs location").kind
        else {
            panic!("not a radio");
        };
        assert_eq!(options.len(), 4);
        set(&mut config, 3);
        assert_eq!(config.appearance.tabs_location, TabsLocation::Right);
        assert_eq!(get(&config), 3);
    }

    #[test]
    fn numbers_stay_in_range() {
        let mut config = Config::default();
        config.terminal.font_size = 48.0;
        let Kind::Number { step, .. } = &field(Section::Appearance, "Font size").kind else {
            panic!("not a number");
        };
        step(&mut config, 1);
        assert!((config.terminal.font_size - 48.0).abs() < f32::EPSILON);
        config.terminal.scrollback = 1000;
        let Kind::Number { step, .. } = &field(Section::Terminal, "Scrollback").kind else {
            panic!("not a number");
        };
        step(&mut config, -1);
        assert_eq!(config.terminal.scrollback, 1000);
    }
}
