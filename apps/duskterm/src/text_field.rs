//! A single-line text field for forms: a cursor, arrow keys, Home and End, Backspace and
//! Delete, and paste. Enter, Escape and Tab are reported to the form.

use dt_core::theme::Theme;
use gpui::{
    ClipboardItem, Context, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Render,
    SharedString, Window, div, prelude::*, px, rgb,
};

pub(crate) enum TextFieldEvent {
    Changed,
    Submit,
    Cancel,
    /// Tab or Shift+Tab: move to the next or the previous field.
    Next {
        back: bool,
    },
}

pub(crate) struct TextField {
    text: String,
    /// Byte index of the cursor, always on a character boundary.
    cursor: usize,
    placeholder: SharedString,
    focus: FocusHandle,
    theme: Theme,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl TextField {
    pub(crate) fn new(
        text: &str,
        placeholder: impl Into<SharedString>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.len(),
            placeholder: placeholder.into(),
            focus: cx.focus_handle(),
            theme,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the text and puts the cursor at its end.
    pub(crate) fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        text.clone_into(&mut self.text);
        self.cursor = self.text.len();
        cx.notify();
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Repaints the field in another theme, as the theme editor's live preview does.
    pub(crate) fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    fn previous_boundary(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    fn next_boundary(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |c| self.cursor + c.len_utf8())
    }

    fn insert(&mut self, text: &str) {
        // One line: pasted line breaks become spaces.
        let clean: String = text
            .chars()
            .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
            .filter(|c| !c.is_control())
            .collect();
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let held = keystroke.modifiers;
        let before = self.text.len();
        let edited = |this: &Self| this.text.len() != before;
        match keystroke.key.as_str() {
            "enter" => cx.emit(TextFieldEvent::Submit),
            "escape" => cx.emit(TextFieldEvent::Cancel),
            "tab" => cx.emit(TextFieldEvent::Next { back: held.shift }),
            "left" => self.cursor = self.previous_boundary(),
            "right" => self.cursor = self.next_boundary(),
            "home" => self.cursor = 0,
            "end" => self.cursor = self.text.len(),
            "backspace" if self.cursor > 0 => {
                let start = self.previous_boundary();
                self.text.replace_range(start..self.cursor, "");
                self.cursor = start;
            }
            "delete" if self.cursor < self.text.len() => {
                let end = self.next_boundary();
                self.text.replace_range(self.cursor..end, "");
            }
            "v" if held.control || held.platform => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.insert(&text);
                }
            }
            "c" if (held.control || held.platform) && !self.text.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.text.clone()));
            }
            _ => {
                if !held.control
                    && !held.alt
                    && !held.platform
                    && let Some(text) = &keystroke.key_char
                {
                    self.insert(text);
                } else {
                    return;
                }
            }
        }
        if edited(self) {
            cx.emit(TextFieldEvent::Changed);
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let focused = self.focus.is_focused(window);
        let border = if focused { theme.primary } else { theme.muted };
        let caret = div()
            .flex_none()
            .w(px(1.5))
            .h(px(16.0))
            .when(focused, |caret| caret.bg(rgb(theme.foreground)));
        let content = if self.text.is_empty() {
            div().flex().items_center().child(caret).child(
                div()
                    .text_color(gpui::Hsla::from(rgb(theme.muted)).opacity(0.7))
                    .child(self.placeholder.clone()),
            )
        } else {
            let (before, after) = self.text.split_at(self.cursor);
            div()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .child(before.to_owned())
                .child(caret)
                .child(after.to_owned())
        };
        div()
            .id("text-field")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus);
                    this.cursor = this.text.len();
                    cx.notify();
                }),
            )
            .w_full()
            .h(px(30.0))
            .px_2()
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(px(3.0))
            .border_1()
            .border_color(gpui::Hsla::from(rgb(border)).opacity(if focused { 1.0 } else { 0.4 }))
            .bg(rgb(theme.background))
            .text_color(rgb(theme.foreground))
            .cursor_text()
            .child(content)
    }
}
