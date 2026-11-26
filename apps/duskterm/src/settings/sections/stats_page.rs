//! The System stats page's bar editor: the page owns it, gives it the saved list and the bar's
//! live values, and saves every change it reports.

use crate::settings::{Settings, SettingsEvent};
use crate::settings_model::Section;
use crate::stats_bar::{BarData, BarSettings};
use crate::stats_editor::{StatsEditor, StatsEditorEvent};
use gpui::{AppContext, Context, Entity, Window};

impl Settings {
    fn stats_bar_settings(&self) -> BarSettings {
        BarSettings::from_table(self.config.module_settings.get(dt_mod_stats::ID))
    }

    /// The editor, made when the page first shows.
    pub(in crate::settings) fn stats_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<StatsEditor> {
        if let Some((editor, _)) = &self.stats_editor {
            return editor.clone();
        }
        let bar = self.stats_bar_settings();
        let (theme, data) = (self.theme, self.stats_data.clone());
        let editor = cx.new(|cx| StatsEditor::new(bar.items, bar.side, data, theme, window, cx));
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            match event {
                StatsEditorEvent::Changed(items) => {
                    crate::stats_bar::write_items(&mut this.config, items);
                    cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
                }
                StatsEditorEvent::Leave => window.focus(&this.focus),
            }
            cx.notify();
        });
        self.stats_editor = Some((editor.clone(), subscription));
        editor
    }

    /// The saved list and side, after the configuration changed.
    pub(in crate::settings) fn sync_stats_editor(&self, cx: &mut Context<Self>) {
        if let Some((editor, _)) = &self.stats_editor {
            let bar = self.stats_bar_settings();
            let theme = self.theme;
            editor.update(cx, |editor, cx| {
                editor.set_config(bar.items, bar.side, theme, cx);
            });
        }
    }

    /// What the bar shows now, for the preview.
    pub(crate) fn set_stats_data(&mut self, data: BarData, cx: &mut Context<Self>) {
        if let Some((editor, _)) = &self.stats_editor {
            let copy = data.clone();
            editor.update(cx, |editor, cx| editor.set_data(copy, cx));
        }
        self.stats_data = data;
    }

    /// Enter on "Bar items": the editor takes the keyboard.
    pub(in crate::settings) fn focus_stats_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current() != Section::Stats {
            return;
        }
        let editor = self.stats_editor(window, cx);
        window.focus(&editor.read(cx).focus_handle());
        cx.notify();
    }

    /// "Reset to default": CPU, memory, disk and network as numbers.
    pub(in crate::settings) fn reset_stats_items(&mut self, cx: &mut Context<Self>) {
        if let Some((editor, _)) = &self.stats_editor {
            editor.update(cx, StatsEditor::reset);
        } else {
            crate::stats_bar::write_items(&mut self.config, &crate::stats_bar::default_items());
            cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        }
    }
}
