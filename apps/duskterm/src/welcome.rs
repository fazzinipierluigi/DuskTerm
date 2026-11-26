//! First-run card. It never takes keyboard focus from the shell.

use crate::workspace::Workspace;
use dt_render::FONT_FAMILY;
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, font, px, rgb,
};

impl Workspace {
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
                    .child(div().text_color(rgb(theme.muted)).child(dt_core::i18n::tr(
                        "Import from Tabby: Settings, Application, Import from Tabby",
                    ))),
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
