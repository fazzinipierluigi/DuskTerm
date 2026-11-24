//! Settings sections and fields, independent of the UI, in Tabby's order and wording.
#![allow(clippy::semicolon_if_nothing_returned, reason = "compact field tables")]

use crate::icons;
use dt_config::{Config, RightClick, TabsLocation};
use dt_core::commands::{Action, actions};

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
}

/// Tabby's sidebar: Application, the prioritized pages, the other pages by title, Config file.
/// Shell exists only on Windows, as in Tabby.
#[cfg(not(windows))]
pub const SECTIONS: [Section; 12] = [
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
];

#[cfg(windows)]
pub const SECTIONS: [Section; 13] = [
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
            Self::Terminal => icons::TERMINAL,
            Self::ColorScheme => icons::PALETTE,
            Self::ConfigSync => icons::CLOUD,
            Self::Hotkeys => icons::KEYBOARD,
            Self::Plugins => icons::PUZZLE,
            Self::Shell => icons::LIST,
            Self::Ssh => icons::WORLD,
            Self::Vault => icons::KEY,
            Self::ConfigFile => icons::CODE,
        }
    }

    /// Prioritized pages come right after Application, before the gap, as Tabby.
    #[must_use]
    pub const fn prioritized(self) -> bool {
        matches!(self, Self::Appearance | Self::Profiles | Self::Terminal)
    }

    /// Explanation shown above the rows.
    #[must_use]
    pub const fn note(self) -> Option<&'static str> {
        match self {
            Self::Hotkeys => Some("Press Enter, then the new keys. Escape cancels."),
            Self::Vault => {
                Some("Vault is an always-encrypted container for secrets such as SSH passwords.")
            }
            Self::Plugins => Some("Press Enter to turn a module on or off. No restart is needed."),
            Self::ConfigFile => Some("Press Enter to open the file. Changes apply when saved."),
            _ => None,
        }
    }
}

/// How a field is edited.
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
    /// A number changed in steps.
    Number {
        get: fn(&Config) -> String,
        step: fn(&mut Config, i32),
    },
    /// Shown as in Tabby but disabled: `DuskTerm` does not support it yet.
    Unsupported,
}

/// One `form-line` of a page.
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

const APPEARANCE: &[Field] = &[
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
        title: "Line padding",
        description: None,
        kind: Kind::Number {
            get: |c| format!("{}", c.terminal.line_padding),
            step: |c, step| {
                c.terminal.line_padding =
                    (c.terminal.line_padding + if step < 0 { -1.0 } else { 1.0 }).clamp(0.0, 20.0);
            },
        },
    },
];

const TERMINAL: &[Field] = &[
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
        "Scroll on input",
        Some("Scrolls the terminal to the bottom on user input"),
        |c| c.terminal.scroll_on_input,
        |c, on| c.terminal.scroll_on_input = on,
    ),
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
    toggle(
        "Copy on select",
        None,
        |c| c.terminal.copy_on_select,
        |c, on| c.terminal.copy_on_select = on,
    ),
    toggle(
        "Warn on multi-line paste",
        Some("Show a confirmation box when pasting multiple lines"),
        |c| c.terminal.warn_on_multiline_paste,
        |c, on| c.terminal.warn_on_multiline_paste = on,
    ),
    toggle(
        "Restore terminal tabs on app start",
        None,
        |c| c.general.recover_tabs,
        |c, on| c.general.recover_tabs = on,
    ),
    toggle(
        "Shell integration",
        Some("DuskTerm: reports the directory and command marks of new panes"),
        |c| c.terminal.shell_integration,
        |c, on| c.terminal.shell_integration = on,
    ),
];

const WINDOW: &[Field] = &[
    Field {
        title: "Tabs location",
        description: None,
        kind: Kind::Choice {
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
        kind: Kind::Choice {
            options: &["Dynamic", "Fixed"],
            get: |c| usize::from(!c.appearance.flex_tabs),
            set: |c, index| c.appearance.flex_tabs = index == 0,
        },
    },
    toggle(
        "Hide tab index",
        None,
        |c| c.terminal.hide_tab_index,
        |c, on| c.terminal.hide_tab_index = on,
    ),
    toggle(
        "Close the window after closing the last tab",
        None,
        |c| c.appearance.last_tab_closes_window,
        |c, on| c.appearance.last_tab_closes_window = on,
    ),
    toggle(
        "Cycle tabs",
        Some("DuskTerm: moving past the last tab returns to the first"),
        |c| c.appearance.cycle_tabs,
        |c, on| c.appearance.cycle_tabs = on,
    ),
    toggle(
        "Show welcome tab",
        Some("DuskTerm: the welcome tab on first start"),
        |c| c.general.enable_welcome_tab,
        |c, on| c.general.enable_welcome_tab = on,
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
        kind: Kind::Unsupported,
    },
];

/// Editable fields of a page.
#[must_use]
pub const fn fields(section: Section) -> &'static [Field] {
    match section {
        Section::Appearance => APPEARANCE,
        Section::Terminal => TERMINAL,
        Section::Window => WINDOW,
        _ => &[],
    }
}

/// Actions that can be rebound.
pub fn bindable_actions() -> impl Iterator<Item = &'static Action> {
    actions().iter()
}

/// Keys currently bound to an action.
#[must_use]
pub fn binding_text(config: &Config, action: &Action) -> String {
    let keys = config.hotkeys.get(action.id).map_or_else(
        || {
            action
                .keys
                .iter()
                .map(|key| (*key).to_owned())
                .collect::<Vec<_>>()
        },
        Clone::clone,
    );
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

    #[test]
    fn sidebar_order_is_tabbys() {
        let titles: Vec<&str> = SECTIONS.iter().map(|s| s.title()).collect();
        assert_eq!(titles[0], "Application");
        assert_eq!(titles.last(), Some(&"Config file"));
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
    fn choices_set_by_index() {
        let mut config = Config::default();
        let Kind::Choice { get, set, options } = &field(Section::Window, "Tabs location").kind
        else {
            panic!("not a choice");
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
