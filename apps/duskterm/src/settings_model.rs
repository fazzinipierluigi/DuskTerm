//! Settings sections and fields, independent of the UI.
#![allow(clippy::semicolon_if_nothing_returned, reason = "compact field tables")]

use dt_config::{Config, RightClick, TabsLocation};
use dt_core::commands::{Action, actions};

/// A settings page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    Appearance,
    ColorScheme,
    Terminal,
    Hotkeys,
    Profiles,
    Window,
    Vault,
    Modules,
    ConfigFile,
}

/// All pages in display order.
pub const SECTIONS: [Section; 9] = [
    Section::Appearance,
    Section::ColorScheme,
    Section::Terminal,
    Section::Hotkeys,
    Section::Profiles,
    Section::Window,
    Section::Vault,
    Section::Modules,
    Section::ConfigFile,
];

impl Section {
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::ColorScheme => "Color scheme",
            Self::Terminal => "Terminal",
            Self::Hotkeys => "Hotkeys",
            Self::Profiles => "Profiles & connections",
            Self::Window => "Window",
            Self::Vault => "Vault",
            Self::Modules => "Modules & plugins",
            Self::ConfigFile => "Config file",
        }
    }

    /// Explanation shown above the rows.
    #[must_use]
    pub const fn note(self) -> Option<&'static str> {
        match self {
            Self::ColorScheme => Some("Press Enter to choose from all bundled schemes."),
            Self::Hotkeys => Some("Press Enter, then the new keys. Escape cancels."),
            Self::Vault => {
                Some("Vault is an always-encrypted container for secrets such as SSH passwords.")
            }
            Self::Modules => Some("Press Enter to turn a module on or off. No restart is needed."),
            Self::ConfigFile => Some("Press Enter to open the file. Changes apply when saved."),
            _ => None,
        }
    }
}

/// An editable option.
pub struct Field {
    pub label: &'static str,
    pub value: fn(&Config) -> String,
    pub change: fn(&mut Config, i32),
}

fn on_off(value: bool) -> String {
    if value { "On" } else { "Off" }.to_owned()
}

fn cycle<T: Copy + Eq>(list: &[T], current: T, step: i32) -> T {
    let len = list.len();
    let index = list.iter().position(|item| *item == current).unwrap_or(0);
    let target = if step < 0 {
        (index + len - 1) % len
    } else {
        (index + 1) % len
    };
    list[target]
}

const TABS: [TabsLocation; 4] = [
    TabsLocation::Top,
    TabsLocation::Bottom,
    TabsLocation::Left,
    TabsLocation::Right,
];
const RIGHT_CLICK: [RightClick; 3] = [RightClick::Menu, RightClick::Paste, RightClick::Off];

const APPEARANCE: &[Field] = &[
    Field {
        label: "Tabs location",
        value: |c| format!("{:?}", c.appearance.tabs_location),
        change: |c, step| {
            c.appearance.tabs_location = cycle(&TABS, c.appearance.tabs_location, step)
        },
    },
    Field {
        label: "Flexible tabs",
        value: |c| on_off(c.appearance.flex_tabs),
        change: |c, _| c.appearance.flex_tabs ^= true,
    },
    Field {
        label: "Cycle tabs",
        value: |c| on_off(c.appearance.cycle_tabs),
        change: |c, _| c.appearance.cycle_tabs ^= true,
    },
];

const TERMINAL: &[Field] = &[
    Field {
        label: "Font size",
        value: |c| format!("{}", c.terminal.font_size),
        change: |c, step| {
            c.terminal.font_size =
                (c.terminal.font_size + if step < 0 { -1.0 } else { 1.0 }).clamp(6.0, 48.0)
        },
    },
    Field {
        label: "Line padding",
        value: |c| format!("{}", c.terminal.line_padding),
        change: |c, step| {
            c.terminal.line_padding =
                (c.terminal.line_padding + if step < 0 { -1.0 } else { 1.0 }).clamp(0.0, 20.0);
        },
    },
    Field {
        label: "Ligatures",
        value: |c| on_off(c.terminal.ligatures),
        change: |c, _| c.terminal.ligatures ^= true,
    },
    Field {
        label: "Scrollback lines (new panes)",
        value: |c| c.terminal.scrollback.to_string(),
        change: |c, step| {
            c.terminal.scrollback = if step < 0 {
                c.terminal.scrollback.saturating_sub(1000).max(1000)
            } else {
                (c.terminal.scrollback + 1000).min(200_000)
            };
        },
    },
    Field {
        label: "Copy on select",
        value: |c| on_off(c.terminal.copy_on_select),
        change: |c, _| c.terminal.copy_on_select ^= true,
    },
    Field {
        label: "Right click",
        value: |c| format!("{:?}", c.terminal.right_click),
        change: |c, step| {
            c.terminal.right_click = cycle(&RIGHT_CLICK, c.terminal.right_click, step)
        },
    },
    Field {
        label: "Paste on middle click",
        value: |c| on_off(c.terminal.paste_on_middle_click),
        change: |c, _| c.terminal.paste_on_middle_click ^= true,
    },
    Field {
        label: "Warn on multiline paste",
        value: |c| on_off(c.terminal.warn_on_multiline_paste),
        change: |c, _| c.terminal.warn_on_multiline_paste ^= true,
    },
    Field {
        label: "Scroll to bottom on input",
        value: |c| on_off(c.terminal.scroll_on_input),
        change: |c, _| c.terminal.scroll_on_input ^= true,
    },
    Field {
        label: "Shell integration (new panes)",
        value: |c| on_off(c.terminal.shell_integration),
        change: |c, _| c.terminal.shell_integration ^= true,
    },
];

const WINDOW: &[Field] = &[
    Field {
        label: "Last tab closes window",
        value: |c| on_off(c.appearance.last_tab_closes_window),
        change: |c, _| c.appearance.last_tab_closes_window ^= true,
    },
    Field {
        label: "Restore tabs at startup",
        value: |c| on_off(c.general.recover_tabs),
        change: |c, _| c.general.recover_tabs ^= true,
    },
    Field {
        label: "Show welcome tab",
        value: |c| on_off(c.general.enable_welcome_tab),
        change: |c, _| c.general.enable_welcome_tab ^= true,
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

    #[test]
    fn location_cycles_both_ways() {
        let mut config = Config::default();
        (APPEARANCE[0].change)(&mut config, 1);
        assert_eq!(config.appearance.tabs_location, TabsLocation::Bottom);
        (APPEARANCE[0].change)(&mut config, -1);
        (APPEARANCE[0].change)(&mut config, -1);
        assert_eq!(config.appearance.tabs_location, TabsLocation::Right);
    }

    #[test]
    fn numbers_stay_in_range() {
        let mut config = Config::default();
        config.terminal.font_size = 48.0;
        (TERMINAL[0].change)(&mut config, 1);
        assert!((config.terminal.font_size - 48.0).abs() < f32::EPSILON);
        config.terminal.scrollback = 1000;
        (TERMINAL[1].change)(&mut config, -1);
        assert_eq!(config.terminal.scrollback, 1000);
    }

    #[test]
    fn every_section_has_a_title() {
        assert!(SECTIONS.iter().all(|section| !section.title().is_empty()));
    }
}
