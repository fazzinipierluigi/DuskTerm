//! Tabby's Vault, Plugins and Config file pages.

use super::super::{Settings, SettingsEvent};
use crate::settings_ui::{nav_tab, nav_tabs};
use crate::text_area::{TextArea, normalize_newlines, refreshed_text, with_line_ending};
use dt_core::i18n::tr;
use gpui::{
    AppContext, Context, Div, FontWeight, Hsla, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, rgb,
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
        .child(tr(label).to_owned())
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
            .on_click(cx.listener(|this, _, window, cx| {
                this.plugins_tab = 0;
                if cfg!(feature = "wasm") {
                    this.ensure_install_fields(window, cx);
                    this.install_focused = true;
                    if let Some(focus) = this.install_focus(cx) {
                        window.focus(&focus);
                    }
                }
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
            if cfg!(feature = "wasm") {
                return page.child(self.render_plugin_install(cx));
            }
            return page.child(div().mt_3().text_color(muted).child(tr(
                "Installing plugins from the network is not supported yet.",
            )));
        }
        let mut list = div().flex().flex_col();
        for (row, index) in self.shown_modules(cx).into_iter().enumerate() {
            let Some(module) = self.modules.get(index) else {
                continue;
            };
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
                    .children(self.plugin_buttons(row, module, cx)),
            );
        }
        page.child(div().mt_3().mb_3().child(self.plugin_filter.clone()))
            .child(list)
    }

    /// A row's buttons: Enable or Disable, then for a third-party plugin Permissions, Update and
    /// Uninstall, as Tabby's plugin list.
    fn plugin_buttons(
        &self,
        row: usize,
        module: &super::super::ModuleRow,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Stateful<Div>> {
        let theme = self.theme;
        let busy = self.plugin_status.busy.is_some();
        let mut buttons = Vec::new();
        let actions = module.plugin.clone();
        if actions.as_ref().is_none_or(|actions| actions.loadable) {
            let id = module.id.clone();
            buttons.push(
                button(
                    ("plugin-toggle", row),
                    tr(if module.enabled { "Disable" } else { "Enable" }),
                    theme,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.row = row;
                    cx.emit(SettingsEvent::ToggleModule(id.clone()));
                    cx.notify();
                })),
            );
        }
        let Some(actions) = actions else {
            return buttons;
        };
        let emit = |event: SettingsEvent| {
            cx.listener(
                move |this: &mut Self, _: &gpui::ClickEvent, _: &mut gpui::Window, cx| {
                    this.row = row;
                    cx.emit(event.clone());
                    cx.notify();
                },
            )
        };
        if actions.loadable {
            buttons.push(
                button(("plugin-permissions", row), "Permissions", theme)
                    .on_click(emit(SettingsEvent::PluginPermissions(actions.dir.clone()))),
            );
        }
        if actions.updatable && !busy {
            buttons.push(
                button(("plugin-update", row), "Update", theme)
                    .on_click(emit(SettingsEvent::UpdatePlugin(actions.dir.clone()))),
            );
        }
        if !busy {
            buttons.push(
                button(("plugin-uninstall", row), "Uninstall", theme)
                    .text_color(rgb(theme.ansi[1]))
                    .on_click(emit(SettingsEvent::UninstallPlugin(actions.dir))),
            );
        }
        buttons
    }

    /// Reads the config file into the editor. Edits not saved yet stay: the file replaces the
    /// editor's text only while that text is still what was last read.
    pub(in crate::settings) fn load_config_text(&mut self, cx: &mut Context<Self>) {
        self.config_stale = false;
        let file = std::fs::read_to_string(&self.path).unwrap_or_default();
        let editor = self.config_editor.read(cx).text();
        if let Some(text) = refreshed_text(&editor, &self.config_loaded, &file) {
            self.config_editor
                .update(cx, |editor, cx| editor.set_text(&text, cx));
        }
        // A file with Windows line endings is saved back with them.
        self.config_crlf = file.contains("\r\n");
        self.config_loaded = normalize_newlines(&file);
        self.config_check = dt_config::check_config_text(&self.config_editor.read(cx).text());
        self.dump(cx);
    }

    /// Tabby's "Save and apply": only for text the schema accepts.
    pub(in crate::settings) fn save_config_text(&mut self, cx: &mut Context<Self>) {
        let text = self.config_editor.read(cx).text();
        self.config_check = dt_config::check_config_text(&text);
        if self.config_check.is_ok() {
            cx.emit(SettingsEvent::SaveConfigText(with_line_ending(
                &text,
                self.config_crlf,
            )));
        }
        self.dump(cx);
        cx.notify();
    }

    /// "Save and apply" while the text is valid, else Tabby's disabled "Invalid syntax"; the
    /// first problem, with its line and column, shows under the buttons.
    fn config_save_button(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        match &self.config_check {
            Ok(()) => div().child(
                div()
                    .id("config-save")
                    .flex_none()
                    .px_3()
                    .py(px(5.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .bg(rgb(theme.accent))
                    .text_color(rgb(theme.background))
                    .child(tr("Save and apply").to_owned())
                    .on_click(cx.listener(|this, _, _, cx| this.save_config_text(cx))),
            ),
            Err(_) => div().child(
                div()
                    .flex_none()
                    .px_3()
                    .py(px(5.0))
                    .rounded(px(4.0))
                    .bg(rgb(theme.accent))
                    .text_color(rgb(theme.background))
                    .opacity(0.6)
                    .child(tr("Invalid syntax").to_owned()),
            ),
        }
    }

    /// Tabby's Config file page: the file in an editor, the read-only defaults beside it on
    /// demand, and "Save and apply" while the text is valid.
    pub(in crate::settings) fn render_config_file(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.55);
        let heading = |title: &str| {
            div()
                .mb_2()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(title).to_owned())
        };
        let column = |title: &str, view: gpui::AnyView| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(heading(title))
                .child(div().h(px(460.0)).child(view))
        };
        let defaults = self.config_defaults.clone();
        let editors = div()
            .flex()
            .gap_3()
            .child(column("Config file", self.config_editor.clone().into()))
            .children(defaults.map(|view| column("Defaults", view.into())));
        let toolbar = div()
            .flex()
            .items_center()
            .gap_2()
            .mt_3()
            .child(self.config_save_button(cx).flex().flex_1())
            .child(
                button("config-defaults", "Show defaults", theme).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.config_defaults = if this.config_defaults.take().is_some() {
                            None
                        } else {
                            let theme = this.theme;
                            let text = dt_config::default_config_text();
                            Some(cx.new(|cx| TextArea::new(&text, theme, cx).read_only()))
                        };
                        cx.notify();
                    },
                )),
            )
            .child(
                button("config-show", "Show config file", theme).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(dir) = std::path::Path::new(&this.path).parent() {
                            cx.open_url(&format!("file://{}", dir.display()));
                        }
                    },
                )),
            );
        div()
            .flex()
            .flex_col()
            .text_color(rgb(theme.foreground))
            .child(div().text_color(muted).mb_2().child(self.path.clone()))
            .child(editors)
            .child(toolbar)
            .children(self.config_check.as_ref().err().map(|error| {
                div()
                    .mt_2()
                    .text_color(rgb(theme.ansi[1]))
                    .child(SharedString::from(
                        error.lines().next().unwrap_or_default().to_owned(),
                    ))
            }))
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
                    .child(div().text_size(px(20.0)).child(tr(title)))
                    .child(div().text_center().text_color(muted).child(tr(
                        "Vault is an always-encrypted container for secrets such as SSH passwords and private key passphrases.",
                    )))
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
                page.child(div().py_4().text_color(muted).child(tr("Vault is empty")))
            })
            .child(list)
            .child(crate::settings_ui::section_header(tr("Options"), theme))
            .child(crate::settings_ui::form_line(
                tr("Encrypt config file"),
                Some(crate::settings_ui::unsupported(Some(
                    "Puts all of the configuration into the vault",
                ))),
                crate::settings_ui::toggle("vault-encrypt", false, false, theme),
                false,
                theme,
            ))
    }
}
