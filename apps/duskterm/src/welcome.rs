//! First-run card. It never takes keyboard focus from the shell.

use crate::workspace::Workspace;
use dt_render::FONT_FAMILY;
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, font, px, rgb,
};
use std::path::PathBuf;

/// Whether one of `candidates` (Tabby's config file locations) exists.
#[cfg_attr(not(feature = "tabby-import"), allow(dead_code))]
fn found_in(candidates: &[PathBuf]) -> bool {
    candidates.iter().any(|path| path.is_file())
}

/// Whether this machine has a Tabby configuration to import. Checked once, when the first-run
/// card shows; always false without the import built in.
pub(crate) fn tabby_config_found() -> bool {
    #[cfg(feature = "tabby-import")]
    return found_in(&crate::import::candidates());
    #[cfg(not(feature = "tabby-import"))]
    false
}

impl Workspace {
    /// The card's "Import from Tabby": turns the module on and shows the import preview.
    #[cfg(feature = "tabby-import")]
    fn welcome_import(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.enable_module("tabby-import", cx);
        self.preview_tabby_import(window, cx);
    }

    pub(crate) fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = self.theme;
        div()
            .absolute()
            .right(px(16.0))
            .bottom(px(16.0))
            .w(px(310.0))
            .flex()
            .gap_3()
            .p_3()
            .bg(rgb(theme.panel))
            .border_1()
            .border_color(rgb(theme.accent))
            .rounded_md()
            .font(font(FONT_FAMILY))
            .text_size(px(13.0))
            .text_color(rgb(theme.foreground))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .text_color(rgb(theme.accent))
                            .child(dt_core::i18n::tr("Hi, I'm Dusk")),
                    )
                    .child(dt_core::i18n::tr("Ctrl+Shift+P opens commands."))
                    .child(dt_core::i18n::tr("Ctrl+, opens settings."))
                    .children(self.welcome_tabby_row(cx)),
            )
            .child(
                div()
                    .id("welcome-close")
                    .flex_none()
                    .cursor_pointer()
                    .text_color(rgb(theme.muted))
                    .child("×")
                    .on_click(cx.listener(|this, _, window, cx| this.dismiss_welcome(window, cx))),
            )
    }
}

impl Workspace {
    /// "Found a Tabby configuration" and its button, when the card offers the import.
    fn welcome_tabby_row(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !self.welcome_tabby {
            return None;
        }
        let theme = self.theme;
        #[cfg(feature = "tabby-import")]
        let button = div()
            .id("welcome-import-tabby")
            .mt_1()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .bg(rgb(theme.accent))
            .text_color(rgb(theme.panel))
            .child(dt_core::i18n::tr("Import from Tabby"))
            .on_click(cx.listener(|this, _, window, cx| this.welcome_import(window, cx)));
        #[cfg(not(feature = "tabby-import"))]
        let button = {
            let _ = cx;
            div()
        };
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(
                    div()
                        .text_color(rgb(theme.muted))
                        .child(dt_core::i18n::tr("Found a Tabby configuration")),
                )
                .child(button)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::found_in;

    #[test]
    fn welcome_offers_import_when_tabby_config_exists() {
        let dir = std::env::temp_dir().join(format!("dt-welcome-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.yaml");
        std::fs::write(&config, "version: 1\n").unwrap();
        assert!(found_in(&[dir.join("missing.yaml"), config]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn welcome_without_tabby_config_has_no_button() {
        assert!(!found_in(&[
            std::env::temp_dir().join("dt-no-tabby/config.yaml")
        ]));
        assert!(!found_in(&[]));
    }
}
