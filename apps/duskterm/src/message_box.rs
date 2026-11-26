//! Tabby's warning message box (`platform.showMessageBox`): a message and a row of buttons.
//! Enter picks the highlighted button, which starts on the default; Escape picks the cancel one.

use dt_core::i18n::tr;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    Context, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Render, SharedString, Window,
    div, font, prelude::*, px, rgb,
};

/// The index of the chosen button.
pub(crate) struct MessageBoxEvent(pub usize);

pub(crate) struct MessageBox {
    message: SharedString,
    buttons: Vec<SharedString>,
    selected: usize,
    cancel: usize,
    theme: Theme,
    focus: FocusHandle,
}

impl EventEmitter<MessageBoxEvent> for MessageBox {}

impl MessageBox {
    pub(crate) fn new(
        message: impl Into<SharedString>,
        buttons: &[&str],
        default: usize,
        cancel: usize,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            message: SharedString::from(tr(&message.into()).to_owned()),
            buttons: buttons
                .iter()
                .map(|label| SharedString::from(tr(label).to_owned()))
                .collect(),
            selected: default,
            cancel,
            theme,
            focus,
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let count = self.buttons.len().max(1);
        match event.keystroke.key.as_str() {
            "left" => self.selected = (self.selected + count - 1) % count,
            "right" | "tab" => self.selected = (self.selected + 1) % count,
            "enter" | "space" if !event.is_held => cx.emit(MessageBoxEvent(self.selected)),
            "escape" => cx.emit(MessageBoxEvent(self.cancel)),
            _ => {}
        }
        cx.notify();
    }
}

impl Render for MessageBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let mut buttons = div().flex().justify_end().gap_2();
        for (index, label) in self.buttons.iter().enumerate() {
            let selected = index == self.selected;
            buttons = buttons.child(
                div()
                    .id(("message-button", index))
                    .px_3()
                    .py_1()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if selected {
                        rgb(theme.accent).into()
                    } else {
                        gpui::Hsla::from(rgb(theme.foreground)).opacity(0.25)
                    })
                    .when(selected, |button| {
                        button
                            .bg(rgb(theme.accent))
                            .text_color(rgb(theme.background))
                    })
                    .when(!selected, |button| button.text_color(rgb(theme.foreground)))
                    .child(label.clone())
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(MessageBoxEvent(index)))),
            );
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::Hsla::from(rgb(0x00_00_00)).opacity(0.5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::on_key))
                    .w(px(420.0))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_4()
                    .rounded(px(6.0))
                    .bg(rgb(theme.panel))
                    .font(font(FONT_FAMILY))
                    .text_size(px(14.0))
                    .text_color(rgb(theme.foreground))
                    .child(self.message.clone())
                    .child(buttons),
            )
    }
}
