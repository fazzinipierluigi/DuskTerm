//! First-run card with Dusk. It never takes keyboard focus from the shell.

use crate::workspace::Workspace;
use dt_render::FONT_FAMILY;
use gpui::{
    Context, Image, ImageFormat, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, font, img, px, rgb,
};
use std::sync::Arc;

static MASCOT: &[u8] = include_bytes!("../../../docs/assets/web/mascot-720.webp");

/// Decodes nothing until the card is drawn, and is dropped when it is dismissed.
pub(crate) fn mascot() -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Webp, MASCOT.to_vec()))
}

impl Workspace {
    pub(crate) fn render_welcome(
        &self,
        image: Arc<Image>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = self.theme;
        div()
            .absolute()
            .right(px(16.0))
            .bottom(px(16.0))
            .w(px(390.0))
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
            .child(img(image).w(px(84.0)).h(px(84.0)).flex_none())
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
                            .child("Hi, I'm Dusk"),
                    )
                    .child("Ctrl+Shift+P opens commands.")
                    .child("Ctrl+, opens settings.")
                    .child(
                        div()
                            .text_color(rgb(theme.muted))
                            .child("Tabby import is coming soon."),
                    ),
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
