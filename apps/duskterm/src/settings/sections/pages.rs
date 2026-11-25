//! Tabby's Vault, Plugins and Config file pages.

use super::super::{Settings, SettingsEvent};
use crate::settings_ui::{nav_tab, nav_tabs};
use gpui::{
    Context, Div, FontWeight, Hsla, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, font, prelude::FluentBuilder, px, rgb,
};

/// A Tabby `.btn.btn-secondary`.
fn button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    theme: dt_core::theme::Theme,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .px_3()
        .py(px(5.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .bg(Hsla::from(rgb(theme.foreground)).opacity(0.08))
        .hover(|button| button.bg(Hsla::from(rgb(theme.foreground)).opacity(0.14)))
        .child(label.to_owned())
}

impl Settings {
    /// Modules whose name or description contains the search text.
    pub(in crate::settings) fn shown_modules(&self, cx: &gpui::App) -> Vec<usize> {
        let filter = self.plugin_filter.read(cx).text().to_lowercase();
        self.modules
            .iter()
            .enumerate()
            .filter(|(_, module)| {
                filter.is_empty()
                    || module.name.to_lowercase().contains(&filter)
                    || module.description.to_lowercase().contains(&filter)
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// Tabby's plugin list: Installed holds `DuskTerm`'s modules, each with Enable or Disable.
    pub(in crate::settings) fn render_plugins(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.55);
        let tabs = nav_tabs(vec![
            nav_tab(
                "plugins-available",
                "Available",
                self.plugins_tab == 0,
                theme,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.plugins_tab = 0;
                cx.notify();
            })),
            nav_tab(
                "plugins-installed",
                "Installed",
                self.plugins_tab == 1,
                theme,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.plugins_tab = 1;
                cx.notify();
            })),
        ]);
        let page = div()
            .flex()
            .flex_col()
            .text_color(rgb(theme.foreground))
            .child(tabs);
        if self.plugins_tab == 0 {
            return page.child(
                div()
                    .mt_3()
                    .text_color(muted)
                    .child("Installing plugins from the network is not supported yet."),
            );
        }
        let mut list = div().flex().flex_col();
        for (row, index) in self.shown_modules(cx).into_iter().enumerate() {
            let Some(module) = self.modules.get(index) else {
                continue;
            };
            let id = module.id.clone();
            list = list.child(
                div()
                    .id(("plugin-row", row))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.06))
                    .when(row == self.row, |line| {
                        line.bg(Hsla::from(rgb(theme.foreground)).opacity(0.05))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .child(module.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(module.description.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(module.state.clone()),
                            ),
                    )
                    .child(
                        button(
                            ("plugin-toggle", row),
                            if module.enabled { "Disable" } else { "Enable" },
                            theme,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.row = row;
                            cx.emit(SettingsEvent::ToggleModule(id.clone()));
                            cx.notify();
                        })),
                    ),
            );
        }
        page.child(div().mt_3().mb_3().child(self.plugin_filter.clone()))
            .child(list)
    }

    /// Re-reads the config file shown on the Config file page.
    pub(in crate::settings) fn load_config_text(&mut self) {
        self.config_text = std::fs::read_to_string(&self.path).unwrap_or_default();
    }

    /// Tabby's Config file page: the file, its syntax state, and the defaults.
    pub(in crate::settings) fn render_config_file(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.55);
        let tabs = nav_tabs(vec![
            nav_tab("config-file", "Config file", self.config_tab == 0, theme).on_click(
                cx.listener(|this, _, _, cx| {
                    this.config_tab = 0;
                    this.load_config_text();
                    cx.notify();
                }),
            ),
            nav_tab("config-defaults", "Defaults", self.config_tab == 1, theme).on_click(
                cx.listener(|this, _, _, cx| {
                    this.config_tab = 1;
                    cx.notify();
                }),
            ),
        ]);
        let (text, check) = if self.config_tab == 1 {
            (dt_config::default_config_text(), None)
        } else {
            (
                self.config_text.clone(),
                Some(dt_config::check_config_text(&self.config_text)),
            )
        };
        let toolbar = div()
            .flex()
            .items_center()
            .gap_2()
            .mb_3()
            .when(self.config_tab == 0, |bar| {
                bar.child(
                    button("config-open", "Open in editor", theme)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenConfig))),
                )
                .child(
                    button("config-show", "Show config file", theme).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(dir) = std::path::Path::new(&this.path).parent() {
                                cx.open_url(&format!("file://{}", dir.display()));
                            }
                        },
                    )),
                )
            })
            .children(check.map(|check| {
                match check {
                    Ok(()) => div()
                        .text_color(muted)
                        .child("Changes apply when the file is saved."),
                    Err(error) => div()
                        .text_color(rgb(theme.ansi[1]))
                        .child(SharedString::from(format!("Invalid syntax: {error}"))),
                }
            }));
        div()
            .flex()
            .flex_col()
            .text_color(rgb(theme.foreground))
            .child(tabs)
            .child(div().text_color(muted).mb_2().child(self.path.clone()))
            .child(toolbar)
            .child(
                div()
                    .id("config-text")
                    .p_3()
                    .rounded(px(4.0))
                    .bg(rgb(theme.panel))
                    .font(font(dt_render::FONT_FAMILY))
                    .text_size(px(12.0))
                    .max_h(px(520.0))
                    .overflow_y_scroll()
                    .children(
                        text.lines()
                            .map(|line| div().whitespace_nowrap().child(line.to_owned()))
                            .collect::<Vec<_>>(),
                    ),
            )
    }
}

#[cfg(feature = "vault")]
impl Settings {
    /// Tabby's Vault page: a centered call to action until the vault is open, then the Options
    /// buttons, the secrets with their ⋮ menu, and the Encrypt config file option.
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    pub(in crate::settings) fn render_vault(&self, cx: &mut Context<Self>) -> Div {
        use crate::vault::VaultAction;
        let theme = self.theme;
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.55);
        let emit = |action: VaultAction| {
            cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::Vault(action.clone())))
        };
        let page = div().flex().flex_col().text_color(rgb(theme.foreground));
        let first = self.vault.first().and_then(|row| row.action.clone());
        if let Some(action @ (VaultAction::Setup | VaultAction::Unlock)) = first {
            let (title, label) = match action {
                VaultAction::Setup => ("Vault is not configured", "Set master passphrase"),
                _ => ("Vault is locked", "Show vault contents"),
            };
            return page.items_center().py_6().child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(
                        gpui::svg()
                            .path(crate::icons::KEY)
                            .size(px(40.0))
                            .text_color(rgb(theme.foreground)),
                    )
                    .child(div().text_size(px(20.0)).child(title))
                    .child(div().text_center().text_color(muted).child(
                        "Vault is an always-encrypted container for secrets such as SSH passwords and private key passphrases.",
                    ))
                    .child(
                        button("vault-main", label, theme)
                            .bg(rgb(theme.selection_bg))
                            .text_color(rgb(theme.selection_fg))
                            .on_click(emit(action)),
                    ),
            );
        }
        let options = div()
            .flex()
            .gap_2()
            .mb_4()
            .child(
                button("vault-passphrase", "Change the master passphrase", theme)
                    .on_click(emit(VaultAction::ChangePassphrase)),
            )
            .child(
                button("vault-erase", "Erase the Vault", theme).on_click(emit(VaultAction::Erase)),
            );
        let mut list = div().flex().flex_col();
        let mut empty = true;
        for (row, line) in self.vault.iter().enumerate() {
            let Some(VaultAction::Secret(key)) = &line.action else {
                continue;
            };
            empty = false;
            let key = key.clone();
            list = list.child(
                div()
                    .id(("vault-secret", row))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.06))
                    .when(row == self.row, |item| {
                        item.bg(Hsla::from(rgb(theme.foreground)).opacity(0.05))
                    })
                    .child(
                        gpui::svg()
                            .path(crate::icons::KEY)
                            .size(px(14.0))
                            .text_color(rgb(theme.foreground)),
                    )
                    .child(div().flex_1().child(line.label.clone()))
                    .child(
                        div()
                            .id(("vault-menu", row))
                            .px_2()
                            .cursor_pointer()
                            .child("\u{22ee}")
                            .on_click(emit(VaultAction::Secret(key))),
                    ),
            );
        }
        page.child(options)
            .when(empty, |page| {
                page.child(div().py_4().text_color(muted).child("Vault is empty"))
            })
            .child(list)
            .child(crate::settings_ui::section_header("Options", theme))
            .child(crate::settings_ui::form_line(
                "Encrypt config file",
                Some(crate::settings_ui::unsupported(Some(
                    "Puts all of the configuration into the vault",
                ))),
                crate::settings_ui::toggle("vault-encrypt", false, false, theme),
                false,
                theme,
            ))
    }
}
