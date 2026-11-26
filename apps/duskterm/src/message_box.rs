//! Tabby's warning message box (`platform.showMessageBox`): a message and a row of buttons.
//! Enter picks the highlighted button, which starts on the default; Escape picks the cancel one.

use crate::workspace::Workspace;
use dt_core::i18n::tr;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    AppContext as _, Context, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Render,
    SharedString, Window, div, font, prelude::*, px, rgb,
};

/// The index of the chosen button.
pub(crate) struct MessageBoxEvent(pub usize);

/// How a detail line is colored, as a diff: unchanged, only here, only on the other side.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(not(feature = "sync"), allow(dead_code))]
pub(crate) enum Tone {
    Plain,
    Heading,
    Removed,
    Added,
}

pub(crate) struct MessageBox {
    message: SharedString,
    /// Monospaced detail below the message, such as a diff. Empty for a plain question.
    lines: Vec<(SharedString, Tone)>,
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
            lines: Vec::new(),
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

    /// Adds detail lines, already translated where they need it.
    pub(crate) fn with_lines(mut self, lines: Vec<(SharedString, Tone)>) -> Self {
        self.lines = lines;
        self
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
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
        let detail = (!self.lines.is_empty()).then(|| {
            let muted = gpui::Hsla::from(rgb(theme.foreground)).opacity(0.25);
            let mut list = div()
                .id("message-lines")
                .flex()
                .flex_col()
                .max_h(px(360.0))
                .overflow_y_scroll()
                .p_2()
                .rounded(px(4.0))
                .border_1()
                .border_color(muted)
                .bg(rgb(theme.background))
                .text_size(px(12.0));
            for (text, tone) in &self.lines {
                let line = div().whitespace_nowrap().child(text.clone());
                list = list.child(match tone {
                    Tone::Plain => line.text_color(rgb(theme.muted)),
                    Tone::Heading => line.text_color(rgb(theme.accent)).pt_1(),
                    Tone::Removed => line
                        .text_color(rgb(theme.ansi[9]))
                        .bg(gpui::Hsla::from(rgb(theme.ansi[1])).opacity(0.15)),
                    Tone::Added => line
                        .text_color(rgb(theme.ansi[10]))
                        .bg(gpui::Hsla::from(rgb(theme.ansi[2])).opacity(0.15)),
                });
            }
            list
        });
        let width = if self.lines.is_empty() { 420.0 } else { 640.0 };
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
                    .w(px(width))
                    .max_w_full()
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
                    .children(detail)
                    .child(buttons),
            )
    }
}

/// What to do with the button chosen in a workspace dialog.
pub(crate) type DialogDone =
    Box<dyn FnOnce(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)>;

impl Workspace {
    /// Shows Tabby's message box over the workspace. The last button cancels; `default` starts
    /// highlighted (Tabby's warnings start on the cancel button, its update question on Update).
    #[cfg_attr(
        not(any(feature = "sync", feature = "updater")),
        allow(dead_code, reason = "used by sync and the updater")
    )]
    #[allow(
        clippy::too_many_arguments,
        reason = "the message box's parts, then GPUI's"
    )]
    pub(crate) fn show_dialog(
        &mut self,
        message: &str,
        buttons: &[&str],
        default: usize,
        lines: Vec<(SharedString, Tone)>,
        done: DialogDone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let cancel = buttons.len().saturating_sub(1);
        let dialog = cx.new(|cx| {
            MessageBox::new(
                message.to_owned(),
                buttons,
                default,
                cancel,
                theme,
                window,
                cx,
            )
            .with_lines(lines)
        });
        let mut done = Some(done);
        let subscription = cx.subscribe_in(&dialog, window, move |this, _, event, window, cx| {
            let MessageBoxEvent(choice) = *event;
            this.dialog = None;
            this.after_change(window, cx);
            if let Some(done) = done.take() {
                done(this, choice, window, cx);
            }
            cx.notify();
        });
        self.dialog = Some((dialog, subscription));
        cx.notify();
    }
}
