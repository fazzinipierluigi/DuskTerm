//! Tabby's Color scheme page: the mode switch and palette options, then one scheme list for
//! dark mode and one for light mode, each with the current scheme's preview.

use super::super::{Settings, SettingsEvent};
use crate::settings_model::COLOR_SCHEME;
use crate::settings_ui::{any, nav_tab, nav_tabs};
use dt_config::{FOLLOW_UI_THEME, SchemeMode};
use dt_core::i18n::tr;
use dt_core::schemes::{Scheme, builtin_schemes, custom_schemes, find_scheme_in};
use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, InteractiveElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, rgb,
};

/// Tabby's `colorSchemePreview`: a short `ls` listing in the scheme's colors.
fn preview(scheme: &Scheme) -> Div {
    let colored = |text: &'static str, color: u32| div().text_color(rgb(color)).child(text);
    let bold = |text: &'static str, color: u32| colored(text, color).font_weight(FontWeight::BOLD);
    let line = || div().flex().whitespace_nowrap();
    let ansi = scheme.ansi;
    div()
        .mt(px(10.0))
        .ml(px(10.0))
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(4.0))
        .overflow_hidden()
        .text_size(px(11.0))
        .bg(rgb(scheme.background))
        .text_color(rgb(scheme.foreground))
        .child(
            line()
                .child(colored("john", ansi[2]))
                .child(colored("@", ansi[6]))
                .child(colored("doe-pc", ansi[4]))
                .child(bold("$", ansi[1]))
                .child(" ls ")
                .child(div().w(px(7.0)).bg(rgb(scheme.cursor)).child(" ")),
        )
        .child(
            line()
                .child("-rwxr-xr-x  1 root ")
                .child(bold("Documents", ansi[3])),
        )
        .child(
            line()
                .child("-rwxr-xr-x  1 root ")
                .child(bold("Downloads", ansi[0]).bg(rgb(ansi[2]))),
        )
        .child(
            line()
                .child("-rwxr-xr-x  1 root ")
                .child(bold("Pictures", ansi[0]).bg(rgb(ansi[8]))),
        )
        .child(
            line()
                .child("-rwxr-xr-x  1 root ")
                .child(bold("Music", ansi[12])),
        )
}

/// Tabby's two rows of eight swatches beside each scheme name.
fn swatches(scheme: &Scheme) -> Div {
    let row = |colors: &[u32]| {
        div().flex().children(
            colors
                .iter()
                .map(|color| div().size(px(10.0)).bg(rgb(*color))),
        )
    };
    div()
        .flex()
        .flex_col()
        .child(row(&scheme.ansi[..8]))
        .child(row(&scheme.ansi[8..]))
}

impl Settings {
    /// The scheme list shown first: light when the light scheme applies, as Tabby's default tab.
    pub(in crate::settings) fn default_scheme_tab(&self) -> usize {
        usize::from(self.config.appearance.color_scheme_mode == SchemeMode::Light)
    }

    fn scheme_name(&self) -> &str {
        if self.scheme_tab == 1 {
            &self.config.appearance.light_color_scheme
        } else {
            &self.config.appearance.color_scheme
        }
    }

    /// Selects `name` for the list being shown.
    pub(in crate::settings) fn select_scheme(&mut self, name: &str, cx: &mut Context<Self>) {
        let target = if self.scheme_tab == 1 {
            &mut self.config.appearance.light_color_scheme
        } else {
            &mut self.config.appearance.color_scheme
        };
        name.clone_into(target);
        cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        self.dump(cx);
        cx.notify();
    }

    /// Schemes whose name contains the filter, ignoring case, as Tabby's search.
    pub(in crate::settings) fn filtered_schemes(&self, cx: &gpui::App) -> Vec<&'static Scheme> {
        let filter = self.scheme_filter.read(cx).text().to_lowercase();
        // The user's own schemes come first, as Tabby lists custom schemes above the others.
        custom_schemes(&self.config)
            .into_iter()
            .chain(builtin_schemes().iter())
            .filter(|scheme| filter.is_empty() || scheme.name.to_lowercase().contains(&filter))
            .collect()
    }

    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    pub(in crate::settings) fn render_color_scheme(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let tabs = nav_tabs(vec![
            nav_tab("scheme-dark", "Dark mode", self.scheme_tab == 0, theme).on_click(cx.listener(
                |this, _, _, cx| {
                    this.scheme_tab = 0;
                    cx.notify();
                },
            )),
            nav_tab("scheme-light", "Light mode", self.scheme_tab == 1, theme).on_click(
                cx.listener(|this, _, _, cx| {
                    this.scheme_tab = 1;
                    cx.notify();
                }),
            ),
        ]);
        let current_name = self.scheme_name().to_owned();
        let light = self.scheme_tab == 1;
        // "Follow the UI theme" previews the scheme of the theme this tab's system would use.
        let followed = dt_core::theme::slot_scheme(&self.config, &[], light, !light);
        let following = current_name == FOLLOW_UI_THEME;
        let current = if following {
            Some(followed)
        } else {
            find_scheme_in(&self.config, &current_name).copied()
        };
        let shown_name = if following {
            tr(FOLLOW_UI_THEME).to_owned()
        } else {
            current_name.clone()
        };
        let head = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .mr_2()
                            .font_weight(FontWeight::BOLD)
                            .child(tr("Current color scheme")),
                    )
                    .child(shown_name),
            )
            .children(current.as_ref().map(preview))
            .child(
                div()
                    .mt_3()
                    .mb_4()
                    .h(px(1.0))
                    .bg(Hsla::from(rgb(theme.foreground)).opacity(0.1)),
            )
            .child(div().mb_3().child(self.scheme_filter.clone()));
        let filter = self.scheme_filter.read(cx).text().to_lowercase();
        let follow_label = tr(FOLLOW_UI_THEME);
        // The scheme of the UI theme first, as the default of new configurations.
        let follow_row =
            (filter.is_empty() || follow_label.to_lowercase().contains(&filter)).then(|| {
                any(scheme_row(
                    div().id("scheme-follow"),
                    follow_label.to_owned(),
                    &followed,
                    following,
                    theme,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.select_scheme(FOLLOW_UI_THEME, cx);
                })))
            });
        let rows: Vec<AnyElement> = follow_row
            .into_iter()
            .chain(
                self.filtered_schemes(cx)
                    .into_iter()
                    .enumerate()
                    .map(|(index, scheme)| {
                        let name = scheme.name;
                        any(scheme_row(
                            div().id(("scheme-row", index)),
                            name.to_owned(),
                            scheme,
                            name == current_name,
                            theme,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.select_scheme(name, cx))))
                    }),
            )
            .collect();
        div()
            .flex()
            .flex_col()
            .text_color(rgb(theme.foreground))
            .child(self.render_fields(COLOR_SCHEME, cx))
            .child(div().mt_4().child(tabs))
            .child(head)
            .child(div().flex().flex_col().mb_3().children(rows))
    }
}

/// One row of the scheme list: check mark, name and swatches.
fn scheme_row(
    row: gpui::Stateful<Div>,
    name: String,
    scheme: &Scheme,
    active: bool,
    theme: dt_core::theme::Theme,
) -> gpui::Stateful<Div> {
    row.flex()
        .items_center()
        .gap_2()
        .px_3()
        .py(px(6.0))
        .cursor_pointer()
        .border_b_1()
        .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.06))
        .when(active, |row| {
            row.bg(rgb(theme.selected_bg))
                .text_color(rgb(theme.selected_fg))
        })
        .when(!active, |row| {
            row.hover(|row| row.bg(Hsla::from(rgb(theme.foreground)).opacity(0.05)))
        })
        .child(
            div()
                .w(px(16.0))
                .child(if active { "\u{2713}" } else { "" }),
        )
        .child(div().flex_1().min_w_0().child(name))
        .child(swatches(scheme))
}
