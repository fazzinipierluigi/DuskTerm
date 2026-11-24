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

/// Tabler icons (MIT), see `assets/icons/LICENSE`.
const ICONS: [(&str, &str); 15] = [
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
];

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
            MINIMIZE, MAXIMIZE, RESTORE, CLOSE, PLUS, SETTINGS, FOLDER, FILE, LINK, LEVEL_UP,
            TRANSFERS, PROFILES, RUN, DELETE, DUPLICATE,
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
