//! Embedded Tabler icons (<https://tabler.io/icons>, MIT). GPUI renders them as masks in the
//! text color.

use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub const MINIMIZE: &str = "icons/minimize.svg";
pub const MAXIMIZE: &str = "icons/maximize.svg";
pub const RESTORE: &str = "icons/restore.svg";
pub const CLOSE: &str = "icons/close.svg";
pub const SPLIT_RIGHT: &str = "icons/layout-columns.svg";
pub const SPLIT_DOWN: &str = "icons/layout-rows.svg";
pub const PANE_MAXIMIZE: &str = "icons/arrows-maximize.svg";
pub const PANE_RESTORE: &str = "icons/arrows-minimize.svg";
pub const PLUS: &str = "icons/plus.svg";
pub const SETTINGS: &str = "icons/settings.svg";
pub const FOLDER: &str = "icons/folder.svg";
pub const FILE: &str = "icons/file.svg";
pub const LINK: &str = "icons/link.svg";
pub const LEVEL_UP: &str = "icons/level-up.svg";
pub const TRANSFERS: &str = "icons/transfers.svg";
pub const PROFILES: &str = "icons/server.svg";
pub const RUN: &str = "icons/player-play.svg";
pub const DELETE: &str = "icons/trash.svg";
pub const DUPLICATE: &str = "icons/duplicate.svg";
pub const HISTORY: &str = "icons/history.svg";
pub const ERASER: &str = "icons/eraser.svg";
pub const NETWORK: &str = "icons/network.svg";
pub const APP_WINDOW: &str = "icons/app-window.svg";
pub const ARROW_RIGHT: &str = "icons/arrow-right.svg";
pub const DESKTOP: &str = "icons/device-desktop.svg";
pub const CPU: &str = "icons/cpu.svg";
pub const TERMINAL: &str = "icons/terminal-2.svg";
pub const PENCIL: &str = "icons/pencil.svg";
pub const SWATCH: &str = "icons/color-swatch.svg";
pub const PALETTE: &str = "icons/palette.svg";
pub const CLOUD: &str = "icons/cloud.svg";
pub const KEYBOARD: &str = "icons/keyboard.svg";
pub const PUZZLE: &str = "icons/puzzle.svg";
pub const LIST: &str = "icons/list.svg";
pub const WORLD: &str = "icons/world.svg";
pub const KEY: &str = "icons/key.svg";
pub const CODE: &str = "icons/code.svg";
pub const CHEVRON_DOWN: &str = "icons/chevron-down.svg";
pub const FOLDER_OPEN: &str = "icons/folder-open.svg";
pub const EYE_OFF: &str = "icons/eye-off.svg";
pub const EYE: &str = "icons/eye.svg";
pub const DOTS: &str = "icons/dots-vertical.svg";
pub const DOTS_HORIZONTAL: &str = "icons/dots.svg";
pub const SEARCH: &str = "icons/search.svg";
pub const LOADER: &str = "icons/loader-2.svg";

/// Tabler icons (MIT), see `assets/icons/LICENSE`.
const ICONS: &[(&str, &str)] = &[
    (MINIMIZE, include_str!("../assets/icons/minus.svg")),
    (MAXIMIZE, include_str!("../assets/icons/square.svg")),
    (RESTORE, include_str!("../assets/icons/copy.svg")),
    (CLOSE, include_str!("../assets/icons/x.svg")),
    (
        SPLIT_RIGHT,
        include_str!("../assets/icons/layout-columns.svg"),
    ),
    (SPLIT_DOWN, include_str!("../assets/icons/layout-rows.svg")),
    (
        PANE_MAXIMIZE,
        include_str!("../assets/icons/arrows-maximize.svg"),
    ),
    (
        PANE_RESTORE,
        include_str!("../assets/icons/arrows-minimize.svg"),
    ),
    (PLUS, include_str!("../assets/icons/plus.svg")),
    (SETTINGS, include_str!("../assets/icons/settings.svg")),
    (FOLDER, include_str!("../assets/icons/folder.svg")),
    (FILE, include_str!("../assets/icons/file.svg")),
    (LINK, include_str!("../assets/icons/link.svg")),
    (LEVEL_UP, include_str!("../assets/icons/corner-left-up.svg")),
    (
        TRANSFERS,
        include_str!("../assets/icons/arrows-transfer-up-down.svg"),
    ),
    (PROFILES, include_str!("../assets/icons/server.svg")),
    (RUN, include_str!("../assets/icons/player-play.svg")),
    (DELETE, include_str!("../assets/icons/trash.svg")),
    (DUPLICATE, include_str!("../assets/icons/copy.svg")),
    (HISTORY, include_str!("../assets/icons/history.svg")),
    (ERASER, include_str!("../assets/icons/eraser.svg")),
    (NETWORK, include_str!("../assets/icons/network.svg")),
    (APP_WINDOW, include_str!("../assets/icons/app-window.svg")),
    (ARROW_RIGHT, include_str!("../assets/icons/arrow-right.svg")),
    (DESKTOP, include_str!("../assets/icons/device-desktop.svg")),
    (CPU, include_str!("../assets/icons/cpu.svg")),
    (TERMINAL, include_str!("../assets/icons/terminal-2.svg")),
    (PENCIL, include_str!("../assets/icons/pencil.svg")),
    (SWATCH, include_str!("../assets/icons/color-swatch.svg")),
    (PALETTE, include_str!("../assets/icons/palette.svg")),
    (CLOUD, include_str!("../assets/icons/cloud.svg")),
    (KEYBOARD, include_str!("../assets/icons/keyboard.svg")),
    (PUZZLE, include_str!("../assets/icons/puzzle.svg")),
    (LIST, include_str!("../assets/icons/list.svg")),
    (WORLD, include_str!("../assets/icons/world.svg")),
    (KEY, include_str!("../assets/icons/key.svg")),
    (CODE, include_str!("../assets/icons/code.svg")),
    (
        CHEVRON_DOWN,
        include_str!("../assets/icons/chevron-down.svg"),
    ),
    (FOLDER_OPEN, include_str!("../assets/icons/folder-open.svg")),
    (EYE_OFF, include_str!("../assets/icons/eye-off.svg")),
    (EYE, include_str!("../assets/icons/eye.svg")),
    (DOTS, include_str!("../assets/icons/dots-vertical.svg")),
    (DOTS_HORIZONTAL, include_str!("../assets/icons/dots.svg")),
    (SEARCH, include_str!("../assets/icons/search.svg")),
    (LOADER, include_str!("../assets/icons/loader-2.svg")),
];

/// The Tabler icon for one of Tabby's Font Awesome names (`fas fa-history`); a terminal otherwise.
#[must_use]
pub fn for_font_awesome(name: Option<&str>) -> &'static str {
    let name = name.unwrap_or_default();
    let key = name
        .rsplit(' ')
        .next()
        .unwrap_or(name)
        .trim_start_matches("fa-");
    let suffix = |icon: &&(&str, &str, &str)| {
        icon.0
            .rsplit(' ')
            .next()
            .map(|n| n.trim_start_matches("fa-"))
            == Some(key)
    };
    match key {
        // Tabby's built-in profiles use icons outside the catalog.
        "eraser" => ERASER,
        "window-restore" => APP_WINDOW,
        "arrow-right" => ARROW_RIGHT,
        "folder-open" => FOLDER,
        _ => PROFILE_ICONS
            .iter()
            .find(suffix)
            .map_or(TERMINAL, |icon| icon.2),
    }
}

/// Icons offered for profiles and groups, as Tabby's Font Awesome names, with their label and
/// the Tabler icon drawn for them. The name is what the configuration stores, so Tabby's
/// profiles keep their icons.
pub const PROFILE_ICONS: &[(&str, &str, &str)] = &[
    (
        "fas fa-terminal",
        "Terminal",
        "icons/profile/terminal-2.svg",
    ),
    ("fas fa-server", "Server", "icons/profile/server.svg"),
    ("fas fa-hdd", "Disk", "icons/profile/server-2.svg"),
    ("fas fa-database", "Database", "icons/profile/database.svg"),
    (
        "fas fa-network-wired",
        "Network",
        "icons/profile/network.svg",
    ),
    ("fas fa-globe", "Globe", "icons/profile/world.svg"),
    ("fas fa-cloud", "Cloud", "icons/profile/cloud.svg"),
    (
        "fas fa-desktop",
        "Desktop",
        "icons/profile/device-desktop.svg",
    ),
    ("fas fa-laptop", "Laptop", "icons/profile/device-laptop.svg"),
    ("fas fa-microchip", "Chip", "icons/profile/cpu.svg"),
    ("fas fa-wifi", "Wi-Fi", "icons/profile/wifi.svg"),
    ("fas fa-plug", "Plug", "icons/profile/plug.svg"),
    ("fas fa-folder", "Folder", "icons/profile/folder.svg"),
    ("fas fa-home", "Home", "icons/profile/home.svg"),
    ("fas fa-building", "Building", "icons/profile/building.svg"),
    ("fas fa-lock", "Lock", "icons/profile/lock.svg"),
    ("fas fa-key", "Key", "icons/profile/key.svg"),
    ("fas fa-shield-alt", "Shield", "icons/profile/shield.svg"),
    ("fas fa-code", "Code", "icons/profile/code.svg"),
    ("fas fa-cog", "Settings", "icons/profile/settings.svg"),
    ("fas fa-tools", "Tools", "icons/profile/tool.svg"),
    ("fas fa-bug", "Bug", "icons/profile/bug.svg"),
    ("fas fa-flask", "Flask", "icons/profile/flask.svg"),
    ("fas fa-rocket", "Rocket", "icons/profile/rocket.svg"),
    ("fas fa-robot", "Robot", "icons/profile/robot.svg"),
    ("fas fa-user", "User", "icons/profile/user.svg"),
    ("fas fa-users", "Users", "icons/profile/users.svg"),
    ("fas fa-star", "Star", "icons/profile/star.svg"),
    ("fas fa-heart", "Heart", "icons/profile/heart.svg"),
    ("fas fa-box", "Box", "icons/profile/box.svg"),
    ("fas fa-archive", "Archive", "icons/profile/archive.svg"),
    ("fas fa-history", "History", "icons/profile/history.svg"),
    (
        "fas fa-window-maximize",
        "Window",
        "icons/profile/app-window.svg",
    ),
    ("fab fa-ubuntu", "Ubuntu", "icons/profile/brand-ubuntu.svg"),
    ("fab fa-debian", "Debian", "icons/profile/brand-debian.svg"),
    ("fab fa-redhat", "Red Hat", "icons/profile/brand-redhat.svg"),
    ("fab fa-apple", "Apple", "icons/profile/brand-apple.svg"),
    (
        "fab fa-windows",
        "Windows",
        "icons/profile/brand-windows.svg",
    ),
    ("fab fa-docker", "Docker", "icons/profile/brand-docker.svg"),
    ("fab fa-github", "GitHub", "icons/profile/brand-github.svg"),
    ("fab fa-gitlab", "GitLab", "icons/profile/brand-gitlab.svg"),
    ("fab fa-git-alt", "Git", "icons/profile/brand-git.svg"),
    ("fab fa-aws", "AWS", "icons/profile/brand-aws.svg"),
    ("fab fa-microsoft", "Azure", "icons/profile/brand-azure.svg"),
    ("fab fa-google", "Google", "icons/profile/brand-google.svg"),
    ("fab fa-python", "Python", "icons/profile/brand-python.svg"),
];

/// The files behind [`PROFILE_ICONS`].
const PROFILE_ICON_FILES: &[(&str, &str)] = &[
    (
        "icons/profile/terminal-2.svg",
        include_str!("../assets/icons/terminal-2.svg"),
    ),
    (
        "icons/profile/server.svg",
        include_str!("../assets/icons/server.svg"),
    ),
    (
        "icons/profile/server-2.svg",
        include_str!("../assets/icons/server-2.svg"),
    ),
    (
        "icons/profile/database.svg",
        include_str!("../assets/icons/database.svg"),
    ),
    (
        "icons/profile/network.svg",
        include_str!("../assets/icons/network.svg"),
    ),
    (
        "icons/profile/world.svg",
        include_str!("../assets/icons/world.svg"),
    ),
    (
        "icons/profile/cloud.svg",
        include_str!("../assets/icons/cloud.svg"),
    ),
    (
        "icons/profile/device-desktop.svg",
        include_str!("../assets/icons/device-desktop.svg"),
    ),
    (
        "icons/profile/device-laptop.svg",
        include_str!("../assets/icons/device-laptop.svg"),
    ),
    (
        "icons/profile/cpu.svg",
        include_str!("../assets/icons/cpu.svg"),
    ),
    (
        "icons/profile/wifi.svg",
        include_str!("../assets/icons/wifi.svg"),
    ),
    (
        "icons/profile/plug.svg",
        include_str!("../assets/icons/plug.svg"),
    ),
    (
        "icons/profile/folder.svg",
        include_str!("../assets/icons/folder.svg"),
    ),
    (
        "icons/profile/home.svg",
        include_str!("../assets/icons/home.svg"),
    ),
    (
        "icons/profile/building.svg",
        include_str!("../assets/icons/building.svg"),
    ),
    (
        "icons/profile/lock.svg",
        include_str!("../assets/icons/lock.svg"),
    ),
    (
        "icons/profile/key.svg",
        include_str!("../assets/icons/key.svg"),
    ),
    (
        "icons/profile/shield.svg",
        include_str!("../assets/icons/shield.svg"),
    ),
    (
        "icons/profile/code.svg",
        include_str!("../assets/icons/code.svg"),
    ),
    (
        "icons/profile/settings.svg",
        include_str!("../assets/icons/settings.svg"),
    ),
    (
        "icons/profile/tool.svg",
        include_str!("../assets/icons/tool.svg"),
    ),
    (
        "icons/profile/bug.svg",
        include_str!("../assets/icons/bug.svg"),
    ),
    (
        "icons/profile/flask.svg",
        include_str!("../assets/icons/flask.svg"),
    ),
    (
        "icons/profile/rocket.svg",
        include_str!("../assets/icons/rocket.svg"),
    ),
    (
        "icons/profile/robot.svg",
        include_str!("../assets/icons/robot.svg"),
    ),
    (
        "icons/profile/user.svg",
        include_str!("../assets/icons/user.svg"),
    ),
    (
        "icons/profile/users.svg",
        include_str!("../assets/icons/users.svg"),
    ),
    (
        "icons/profile/star.svg",
        include_str!("../assets/icons/star.svg"),
    ),
    (
        "icons/profile/heart.svg",
        include_str!("../assets/icons/heart.svg"),
    ),
    (
        "icons/profile/box.svg",
        include_str!("../assets/icons/box.svg"),
    ),
    (
        "icons/profile/archive.svg",
        include_str!("../assets/icons/archive.svg"),
    ),
    (
        "icons/profile/history.svg",
        include_str!("../assets/icons/history.svg"),
    ),
    (
        "icons/profile/app-window.svg",
        include_str!("../assets/icons/app-window.svg"),
    ),
    (
        "icons/profile/brand-ubuntu.svg",
        include_str!("../assets/icons/brand-ubuntu.svg"),
    ),
    (
        "icons/profile/brand-debian.svg",
        include_str!("../assets/icons/brand-debian.svg"),
    ),
    (
        "icons/profile/brand-redhat.svg",
        include_str!("../assets/icons/brand-redhat.svg"),
    ),
    (
        "icons/profile/brand-apple.svg",
        include_str!("../assets/icons/brand-apple.svg"),
    ),
    (
        "icons/profile/brand-windows.svg",
        include_str!("../assets/icons/brand-windows.svg"),
    ),
    (
        "icons/profile/brand-docker.svg",
        include_str!("../assets/icons/brand-docker.svg"),
    ),
    (
        "icons/profile/brand-github.svg",
        include_str!("../assets/icons/brand-github.svg"),
    ),
    (
        "icons/profile/brand-gitlab.svg",
        include_str!("../assets/icons/brand-gitlab.svg"),
    ),
    (
        "icons/profile/brand-git.svg",
        include_str!("../assets/icons/brand-git.svg"),
    ),
    (
        "icons/profile/brand-aws.svg",
        include_str!("../assets/icons/brand-aws.svg"),
    ),
    (
        "icons/profile/brand-azure.svg",
        include_str!("../assets/icons/brand-azure.svg"),
    ),
    (
        "icons/profile/brand-google.svg",
        include_str!("../assets/icons/brand-google.svg"),
    ),
    (
        "icons/profile/brand-python.svg",
        include_str!("../assets/icons/brand-python.svg"),
    ),
];

/// Dusk, the mascot, on the start page.
pub const MASCOT: &str = "brand/mascot.png";
const MASCOT_PNG: &[u8] = include_bytes!("../assets/brand/mascot.png");

/// Serves the embedded icons to GPUI.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if path == MASCOT {
            return Ok(Some(Cow::Borrowed(MASCOT_PNG)));
        }
        Ok(ICONS
            .iter()
            .chain(PROFILE_ICON_FILES)
            .find(|(name, _)| *name == path)
            .map(|(_, svg)| Cow::Borrowed(svg.as_bytes())))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .chain(PROFILE_ICON_FILES)
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_loads_as_svg() {
        for name in [
            MINIMIZE,
            MAXIMIZE,
            RESTORE,
            CLOSE,
            PLUS,
            SETTINGS,
            FOLDER,
            FILE,
            LINK,
            LEVEL_UP,
            TRANSFERS,
            PROFILES,
            RUN,
            DELETE,
            DUPLICATE,
            HISTORY,
            ERASER,
            NETWORK,
            APP_WINDOW,
            ARROW_RIGHT,
            DESKTOP,
            CPU,
            TERMINAL,
            PENCIL,
        ] {
            let bytes = Icons.load(name).ok().flatten().unwrap_or_default();
            let text = std::str::from_utf8(&bytes).unwrap_or_default();
            assert!(
                text.contains("<svg") && text.trim_end().ends_with("</svg>"),
                "{name}"
            );
        }
        assert!(Icons.load("icons/missing.svg").ok().flatten().is_none());
        assert_eq!(
            Icons.list("icons/").map(|list| list.len()).ok(),
            Some(ICONS.len() + PROFILE_ICON_FILES.len())
        );
    }

    #[test]
    fn profile_icons_load_and_match_tabby_names() {
        for (name, _, path) in PROFILE_ICONS {
            let bytes = Icons.load(path).ok().flatten().unwrap_or_default();
            assert!(
                std::str::from_utf8(&bytes).is_ok_and(|t| t.contains("<svg")),
                "{path}"
            );
            assert_eq!(for_font_awesome(Some(name)), *path, "{name}");
        }
        assert_eq!(
            for_font_awesome(Some("fas fa-database")),
            "icons/profile/database.svg"
        );
        assert_eq!(for_font_awesome(Some("fas fa-unknown")), TERMINAL);
        assert_eq!(for_font_awesome(None), TERMINAL);
    }
}
