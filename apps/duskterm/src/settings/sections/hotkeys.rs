//! Tabby's Hotkeys page: a search box and one row per action with its key chips. A click on a
//! chip records a replacement, × removes it, "Add..." records one more.

use super::super::{Settings, SettingsEvent};
use crate::keys::to_chord;
use crate::settings_model::bindings;
use dt_core::commands::{Action, action, actions};
use dt_core::i18n::tr;
use gpui::{
    Context, Div, Hsla, InteractiveElement, KeyDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, rgb,
};

/// The pause that ends a recorded key sequence.
const RECORD_PAUSE_MS: u64 = 1000;

impl Settings {
    /// Actions whose name or id contains the search text, as Tabby's `hotkeyFilterFn`.
    pub(in crate::settings) fn shown_actions(&self, cx: &gpui::App) -> Vec<&'static Action> {
        let filter = self.hotkey_filter.read(cx).text().to_lowercase();
        actions()
            .iter()
            .filter(|entry| {
                crate::modules::action_module(entry.id)
                    .is_none_or(|module| crate::modules::enabled_in(&self.config, module))
            })
            .filter(|entry| {
                filter.is_empty()
                    || entry.title.to_lowercase().contains(&filter)
                    || entry.id.contains(&filter)
            })
            .collect()
    }

    /// Records the next key press for `id`: it replaces chip `slot`, or is added when `None`.
    pub(in crate::settings) fn start_recording(
        &mut self,
        id: &'static str,
        slot: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.recording = Some((id, slot));
        self.dump(cx);
        cx.notify();
    }

    pub(in crate::settings) fn record(
        &mut self,
        (id, slot): (&'static str, Option<usize>),
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        // Modifier keys alone wait for the real key.
        if matches!(
            event.keystroke.key.as_str(),
            "shift" | "control" | "alt" | "platform" | "function"
        ) {
            return;
        }
        if event.keystroke.key == "escape" {
            self.recording = None;
            self.recorded.clear();
            self.record_task = None;
            return;
        }
        // Tabby records sequences such as Ctrl-K Ctrl-S: more chords may follow within a second.
        self.recorded.push(to_chord(&event.keystroke).to_text());
        self.record_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(RECORD_PAUSE_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_recording(id, slot, cx);
                this.dump(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Stores the recorded chords as one hotkey.
    fn finish_recording(&mut self, id: &'static str, slot: Option<usize>, cx: &mut Context<Self>) {
        self.recording = None;
        self.record_task = None;
        let sequence = std::mem::take(&mut self.recorded).join(" ");
        let Some(entry) = action(id) else {
            return;
        };
        if sequence.is_empty() {
            return;
        }
        let mut keys = bindings(&self.config, entry);
        match slot {
            Some(index) if index < keys.len() => keys[index] = sequence,
            _ if keys.contains(&sequence) => {}
            _ => keys.push(sequence),
        }
        self.config.hotkeys.insert(id.to_owned(), keys);
        cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
    }

    /// "Press the key now", then the chords pressed so far.
    fn recording_label(&self) -> String {
        if self.recorded.is_empty() {
            tr("Press the key now").to_owned()
        } else {
            self.recorded.join(" ")
        }
    }

    /// Removes chip `index` of `id`, as Tabby's ×.
    pub(in crate::settings) fn remove_hotkey(
        &mut self,
        id: &'static str,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = action(id) else {
            return;
        };
        let mut keys = bindings(&self.config, entry);
        if index < keys.len() {
            keys.remove(index);
            self.config.hotkeys.insert(id.to_owned(), keys);
            cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        }
        self.dump(cx);
        cx.notify();
    }

    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    pub(in crate::settings) fn render_hotkeys(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let faded = |opacity: f32| Hsla::from(rgb(theme.foreground)).opacity(opacity);
        let chip = |text: String| {
            div()
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(3.0))
                .bg(faded(0.1))
                .text_size(px(12.0))
                .child(text)
        };
        let mut list = div().flex().flex_col();
        for (row, entry) in self.shown_actions(cx).into_iter().enumerate() {
            let id = entry.id;
            let recording = self.recording.filter(|(recorded, _)| *recorded == id);
            let keys = bindings(&self.config, entry);
            let mut cell = div().flex().flex_wrap().items_center().gap_1();
            for (index, key) in keys.iter().enumerate() {
                let replacing = recording.is_some_and(|(_, slot)| slot == Some(index));
                let body = if replacing {
                    div().child(chip(self.recording_label()))
                } else {
                    key.split_whitespace()
                        .fold(div().flex().gap(px(2.0)), |strokes, stroke| {
                            strokes.child(chip(stroke.to_owned()))
                        })
                };
                cell = cell.child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .id(("hotkey-chip", row * 32 + index))
                                .cursor_pointer()
                                .child(body)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.row = row;
                                    this.start_recording(id, Some(index), cx);
                                })),
                        )
                        .child(
                            div()
                                .id(("hotkey-remove", row * 32 + index))
                                .cursor_pointer()
                                .px_1()
                                .text_color(faded(0.5))
                                .hover(|remove| remove.text_color(rgb(theme.foreground)))
                                .child("\u{d7}")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.row = row;
                                    this.remove_hotkey(id, index, cx);
                                })),
                        ),
                );
            }
            let adding = recording.is_some_and(|(_, slot)| slot.is_none());
            let selected = row == self.row;
            cell = cell.child(
                div()
                    .id(("hotkey-add", row))
                    .cursor_pointer()
                    .text_color(faded(if adding || selected || keys.is_empty() {
                        0.8
                    } else {
                        0.0
                    }))
                    .hover(|add| add.text_color(faded(0.8)))
                    .child(if adding {
                        self.recording_label()
                    } else {
                        tr("Add...").to_owned()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.row = row;
                        this.start_recording(id, None, cx);
                    })),
            );
            list = list.child(
                div()
                    .id(("hotkey-row", row))
                    .flex()
                    .items_center()
                    .py(px(6.0))
                    .px_2()
                    .rounded(px(4.0))
                    .when(selected, |line| line.bg(faded(0.05)))
                    .child(div().w(px(380.0)).flex_none().child(tr(entry.title)))
                    .child(cell.flex_1()),
            );
        }
        div()
            .flex()
            .flex_col()
            .text_color(rgb(theme.foreground))
            .child(div().mb_4().child(self.hotkey_filter.clone()))
            .child(list)
    }
}
