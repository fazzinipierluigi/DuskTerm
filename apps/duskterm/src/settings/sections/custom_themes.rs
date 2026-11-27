//! Window > Custom theme, "Customize…": opens the theme editor and carries its saves, renames
//! and deletes into the configuration. Only the theme selection changes in `config.toml`.

use super::super::{Settings, SettingsEvent};
use super::profiles::PendingAsk;
use crate::theme_editor::{ThemeEditor, ThemeEditorEvent};
use dt_config::FOLLOW_SYSTEM;
use dt_core::i18n::tr_with;
use dt_core::theme::is_dark;
use dt_core::ui_themes::{delete_ui_theme, forget_theme, rename_theme, select_theme, themes_dir};
use gpui::{AppContext, Context, Entity, Window};

impl Settings {
    /// The UI theme the window shows: under "Follow the system theme", the dark or the light
    /// one, as the current look is dark or light.
    fn shown_ui_theme(&self) -> &str {
        let appearance = &self.config.appearance;
        if appearance.theme != FOLLOW_SYSTEM {
            &appearance.theme
        } else if is_dark(self.theme.background) {
            &appearance.dark_theme
        } else {
            &appearance.light_theme
        }
    }

    pub(in crate::settings) fn open_theme_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.theme_editor.is_some() {
            return;
        }
        let (look, shown, custom) = (
            self.theme,
            self.shown_ui_theme().to_owned(),
            self.custom_themes.clone(),
        );
        let editor = cx.new(|cx| ThemeEditor::new(&look, &shown, custom, themes_dir(), window, cx));
        let subscription = cx.subscribe_in(&editor, window, Self::on_theme_editor);
        self.theme_editor = Some((editor, subscription));
        self.dump(cx);
        cx.notify();
    }

    fn on_theme_editor(
        &mut self,
        _: &Entity<ThemeEditor>,
        event: &ThemeEditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ThemeEditorEvent::Preview(draft) => {
                cx.emit(SettingsEvent::PreviewTheme(Some(draft.clone())));
            }
            ThemeEditorEvent::Saved {
                name,
                previous,
                dark,
            } => {
                let appearance = &mut self.config.appearance;
                if let Some(previous) = previous.as_deref().filter(|old| old != name) {
                    rename_theme(appearance, previous, name);
                }
                select_theme(appearance, name, *dark);
                cx.emit(SettingsEvent::ThemesChanged(Box::new(self.config.clone())));
            }
            ThemeEditorEvent::Delete(name) => {
                let message = tr_with(
                    "Delete the theme \"{name}\"? Its file is removed.",
                    &[("name", name)],
                );
                self.ask(
                    PendingAsk::Theme(name.clone()),
                    message,
                    &["Delete", "Keep"],
                    1,
                    window,
                    cx,
                );
            }
            ThemeEditorEvent::Closed => self.close_theme_editor(window, cx),
        }
        self.dump(cx);
        cx.notify();
    }

    pub(in crate::settings) fn close_theme_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.theme_editor.take().is_some() {
            cx.emit(SettingsEvent::PreviewTheme(None));
        }
        window.focus(&self.focus);
        self.dump(cx);
        cx.notify();
    }

    /// The answer to Delete: the file goes, and so does the theme's place in the configuration.
    pub(in crate::settings) fn answer_theme_delete(
        &mut self,
        name: &str,
        delete: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !delete {
            if let Some((editor, _)) = &self.theme_editor {
                window.focus(&editor.read(cx).focus_handle(cx));
            }
            return;
        }
        match delete_ui_theme(&themes_dir(), name) {
            Ok(_) => {
                forget_theme(&mut self.config.appearance, name);
                self.close_theme_editor(window, cx);
                cx.emit(SettingsEvent::ThemesChanged(Box::new(self.config.clone())));
            }
            Err(error) => self.status = Some(error),
        }
    }

    /// Keeps the open editor's list of custom themes current.
    pub(in crate::settings) fn sync_theme_editor(&self, cx: &mut Context<Self>) {
        if let Some((editor, _)) = &self.theme_editor {
            let (custom, theme) = (self.custom_themes.clone(), self.theme);
            editor.update(cx, |editor, cx| {
                editor.set_custom(custom, cx);
                editor.set_theme(theme, cx);
            });
        }
    }
}
