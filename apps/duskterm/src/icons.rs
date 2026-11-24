//! Embedded SVG icons for the window chrome. GPUI renders them as masks in the text color.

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

const ICONS: [(&str, &str); 11] = [
    (
        MINIMIZE,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 5h10v1H0z"/></svg>"#,
    ),
    (
        MAXIMIZE,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path fill-rule="evenodd" d="M0 0h10v10H0zM1 1v8h8V1z"/></svg>"#,
    ),
    (
        RESTORE,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path fill-rule="evenodd" d="M2 0h8v8H8V7h1V1H3v1H2zM0 2h8v8H0zM1 3v6h6V3z"/></svg>"#,
    ),
    (
        CLOSE,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 .7.7 0 5 4.3 9.3 0l.7.7L5.7 5 10 9.3l-.7.7L5 5.7.7 10 0 9.3 4.3 5z"/></svg>"#,
    ),
    (
        PLUS,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M7.25 1h1.5v6.25H15v1.5H8.75V15h-1.5V8.75H1v-1.5h6.25z"/></svg>"#,
    ),
    (
        SETTINGS,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill-rule="evenodd" d="M8 2.6a5.4 5.4 0 1 0 0 10.8A5.4 5.4 0 1 0 8 2.6zm0 3.1a2.3 2.3 0 1 1 0 4.6 2.3 2.3 0 1 1 0-4.6z"/><g><rect x="6.7" y=".6" width="2.6" height="3" rx=".5"/><rect x="6.7" y=".6" width="2.6" height="3" rx=".5" transform="rotate(45 8 8)"/><rect x="6.7" y=".6" width="2.6" height="3" rx=".5" transform="rotate(90 8 8)"/><rect x="6.7" y=".6" width="2.6" height="3" rx=".5" transform="rotate(135 8 8)"/><rect x="6.7" y=".6" width="2.6" height="3" rx=".5" transform="rotate(180 8 8)"/><rect x="6.7" y=".6" width="2.6" height="3" rx=".5" transform="rotate(225 8 8)"/><rect x="6.7" y=".6" width="2.6" height="3" rx=".5" transform="rotate(270 8 8)"/><rect x="6.7" y=".6" width="2.6" height="3" rx=".5" transform="rotate(315 8 8)"/></g></svg>"#,
    ),
    (
        FOLDER,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1 3.5C1 2.7 1.7 2 2.5 2h3.6l1.5 1.5h5.9c.8 0 1.5.7 1.5 1.5v7.5c0 .8-.7 1.5-1.5 1.5h-11C1.7 14 1 13.3 1 12.5z"/></svg>"#,
    ),
    (
        FILE,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill-rule="evenodd" d="M3 1h6.5L13 4.5V15H3zm1 1v12h8V5H9V2z"/></svg>"#,
    ),
    (
        LINK,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M6.5 9.5l3-3 1 1-3 3zM4 8l2-2 1 1-2 2a1.4 1.4 0 0 0 2 2l2-2 1 1-2 2a2.8 2.8 0 0 1-4-4zm8 0l-2 2-1-1 2-2a1.4 1.4 0 0 0-2-2L7 7 6 6l2-2a2.8 2.8 0 0 1 4 4z"/></svg>"#,
    ),
    (
        LEVEL_UP,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M8 1l4 4h-3v7H3v-1.5h4.5V5H4z"/></svg>"#,
    ),
    (
        TRANSFERS,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M4 1l3.5 4H5v6H3V5H.5zm8 14l-3.5-4H11V5h2v6h2.5z"/></svg>"#,
    ),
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
            TRANSFERS,
        ] {
            let bytes = Icons.load(name).ok().flatten().unwrap_or_default();
            let text = std::str::from_utf8(&bytes).unwrap_or_default();
            assert!(
                text.starts_with("<svg") && text.ends_with("</svg>"),
                "{name}"
            );
        }
        assert!(Icons.load("icons/missing.svg").ok().flatten().is_none());
        assert_eq!(Icons.list("icons/").map(|list| list.len()).ok(), Some(11));
    }
}
