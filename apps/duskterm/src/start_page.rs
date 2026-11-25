//! Tabby's start page, shown when no tab is open: Dusk the mascot in place of Tabby's logo, the
//! name, the start commands and the version.

use crate::icons;
use crate::workspace::Workspace;
use dt_core::i18n::tr;
use dt_render::FONT_FAMILY;
use gpui::{
    Context, Hsla, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, font, img, prelude::FluentBuilder, px, rgb, svg,
};

/// Tabby's start page commands: label, icon and the action they run.
const COMMANDS: [(&str, &str, &str); 3] = [
    ("New terminal", icons::TERMINAL, "new-tab"),
    (
        "Profiles & connections",
        icons::PROFILES,
        "profile-selector",
    ),
    ("Settings", icons::SETTINGS, "settings"),
];

impl Workspace {
    pub(crate) fn render_start_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = self.theme;
        let faded = |opacity: f32| Hsla::from(rgb(theme.foreground)).opacity(opacity);
        let mut list = div()
            .flex()
            .flex_col()
            .rounded(px(4.0))
            .border_1()
            .border_color(faded(0.1))
            .overflow_hidden();
        for (index, (label, icon, action)) in COMMANDS.into_iter().enumerate() {
            list = list.child(
                div()
                    .id(("start-command", index))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px_4()
                    .py_3()
                    .when(index > 0, |row| row.border_t_1().border_color(faded(0.1)))
                    .bg(rgb(theme.panel))
                    .hover(|row| row.bg(faded(0.08)))
                    .cursor_pointer()
                    .child(
                        svg()
                            .path(icon)
                            .size(px(16.0))
                            .text_color(rgb(theme.accent)),
                    )
                    .child(tr(label).to_owned())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_action(action, window, cx);
                    })),
            );
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .font(font(FONT_FAMILY))
            .text_size(px(14.0))
            .text_color(rgb(theme.foreground))
            .child(
                div().flex_1().flex().items_center().justify_center().child(
                    div()
                        .w(px(300.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(img(icons::MASCOT).w(px(240.0)).h(px(211.0)))
                        .child(
                            div()
                                .mt_2()
                                .mb(px(40.0))
                                .text_size(px(32.0))
                                .child("DuskTerm"),
                        )
                        .child(div().w_full().child(list)),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .px(px(30.0))
                    .py(px(20.0))
                    .bg(gpui::black().opacity(0.3))
                    .text_color(faded(0.6))
                    .child(
                        tr("Version: {version}").replace("{version}", env!("CARGO_PKG_VERSION")),
                    ),
            )
    }
}
