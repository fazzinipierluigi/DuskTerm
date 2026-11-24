//! Embedded Tabler icons (<https://tabler.io/icons>, MIT). GPUI renders them as masks in the
//! text color.

use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub const MINIMIZE: &str = "icons/minimize.svg";
pub const MAXIMIZE: &str = "icons/maximize.svg";
pub const RESTORE: &str = "icons/restore.svg";
pub const CLOSE: &str = "icons/close.svg";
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

/// Tabler icons (MIT), see `assets/icons/LICENSE`.
const ICONS: &[(&str, &str)] = &[
    (MINIMIZE, include_str!("../assets/icons/minus.svg")),
    (MAXIMIZE, include_str!("../assets/icons/square.svg")),
    (RESTORE, include_str!("../assets/icons/copy.svg")),
    (CLOSE, include_str!("../assets/icons/x.svg")),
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
    match key {
        "history" => HISTORY,
        "eraser" => ERASER,
        "network-wired" | "globe" | "server" => NETWORK,
        "window-restore" | "window-maximize" => APP_WINDOW,
        "arrow-right" => ARROW_RIGHT,
        "desktop" => DESKTOP,
        "microchip" => CPU,
        "folder" | "folder-open" => FOLDER,
        _ => TERMINAL,
    }
}

/// Serves the embedded icons to GPUI.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, svg)| Cow::Borrowed(svg.as_bytes())))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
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
            Some(ICONS.len())
        );
    }
}
