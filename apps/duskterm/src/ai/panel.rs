//! The chat panel beside the terminal: the conversation, the approval card and the input.

use super::bridge::{ChatUpdate, Turn};
use crate::text_field::{TextField, TextFieldEvent};
use dt_core::i18n::tr;
use dt_core::theme::Theme;
use dt_mod_ai::agent::TurnEnd;
use dt_mod_ai::tools::{Approval, ApprovalRequest};
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, Window, div, prelude::FluentBuilder, px, rgb,
};
use std::sync::mpsc;

/// What the panel asks of the workspace.
#[derive(Clone, Debug)]
pub(crate) enum AiChatEvent {
    Close,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Speaker {
    User,
    Assistant,
    Notice,
}

struct Line {
    speaker: Speaker,
    text: String,
}

/// A tool call waiting for the user: the request, an editor holding its exact text, and where
/// the answer goes.
struct PendingApproval {
    request: ApprovalRequest,
    editor: Entity<TextField>,
    reply: mpsc::Sender<Approval>,
    _events: Subscription,
}

pub(crate) struct AiChat {
    theme: Theme,
    model: String,
    lines: Vec<Line>,
    input: Entity<TextField>,
    _input_events: Subscription,
    approval: Option<PendingApproval>,
    busy: bool,
    /// The pane the chat reads, chosen when it opened or when a request names one.
    pub(crate) target: Option<String>,
    turns: Option<mpsc::Sender<Turn>>,
    focus: FocusHandle,
}

impl EventEmitter<AiChatEvent> for AiChat {}

impl AiChat {
    pub(crate) fn new(
        theme: Theme,
        model: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextField::new("", tr("Ask about the terminal"), theme, cx));
        let input_events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, TextFieldEvent::Submit) {
                this.submit(window, cx);
            }
        });
        let focus = input.read(cx).focus_handle();
        window.focus(&focus);
        Self {
            theme,
            model,
            lines: Vec::new(),
            input,
            _input_events: input_events,
            approval: None,
            busy: false,
            target: None,
            turns: None,
            focus: cx.focus_handle(),
        }
    }

    /// Connects the panel to a running agent.
    pub(crate) fn attach(&mut self, turns: mpsc::Sender<Turn>) {
        self.turns = Some(turns);
    }

    pub(crate) fn is_attached(&self) -> bool {
        self.turns.is_some()
    }

    pub(crate) fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.approval.as_ref().map_or_else(
            || self.input.read(cx).focus_handle(),
            |pending| pending.editor.read(cx).focus_handle(),
        )
    }

    pub(crate) fn notice(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.lines.push(Line {
            speaker: Speaker::Notice,
            text: text.into(),
        });
        self.dump();
        cx.notify();
    }

    /// Puts text in the input without sending it, for "Generate a command".
    pub(crate) fn prefill(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_text(text, cx));
        window.focus(&self.input.read(cx).focus_handle());
    }

    /// Sends a request on behalf of the user, sharing the target pane for this turn.
    pub(crate) fn ask(&mut self, text: String, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(turns) = &self.turns else {
            self.notice(tr("The AI assistant is not ready."), cx);
            return;
        };
        let share = self.target.iter().cloned().collect();
        self.lines.push(Line {
            speaker: Speaker::User,
            text: text.clone(),
        });
        if turns.send(Turn { text, share }).is_err() {
            self.notice(tr("The AI assistant stopped."), cx);
            return;
        }
        self.busy = true;
        self.lines.push(Line {
            speaker: Speaker::Assistant,
            text: String::new(),
        });
        self.dump();
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.input.update(cx, |input, cx| input.set_text("", cx));
        let _ = window;
        self.ask(text, cx);
    }

    pub(crate) fn on_update(&mut self, update: ChatUpdate, cx: &mut Context<Self>) {
        match update {
            ChatUpdate::Text(text) => match self.lines.last_mut() {
                Some(line) if line.speaker == Speaker::Assistant => line.text.push_str(&text),
                _ => self.lines.push(Line {
                    speaker: Speaker::Assistant,
                    text,
                }),
            },
            ChatUpdate::Done(result) => {
                self.busy = false;
                if self
                    .lines
                    .last()
                    .is_some_and(|line| line.speaker == Speaker::Assistant && line.text.is_empty())
                {
                    self.lines.pop();
                }
                match result {
                    Ok(TurnEnd::Finished) => {}
                    Ok(TurnEnd::StepLimit) => {
                        self.notice(tr("Stopped: too many steps in one request."), cx);
                    }
                    Ok(TurnEnd::TokenLimit) => {
                        self.notice(tr("Stopped: the token limit was reached."), cx);
                    }
                    Err(error) => self.notice(error, cx),
                }
            }
        }
        self.dump();
        cx.notify();
    }

    /// Shows an approval card. The editor holds the exact text; Enter runs it, Escape denies.
    pub(crate) fn request_approval(
        &mut self,
        request: ApprovalRequest,
        reply: mpsc::Sender<Approval>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let editor = cx.new(|cx| TextField::new(&request.text, "", theme, cx));
        let events = cx.subscribe_in(&editor, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Submit => this.answer(true, window, cx),
            TextFieldEvent::Cancel => this.answer(false, window, cx),
            _ => {}
        });
        window.focus(&editor.read(cx).focus_handle());
        // A newer request replaces an older one, which is denied.
        if let Some(old) = self.approval.take() {
            let _ = old.reply.send(Approval::Deny);
        }
        self.approval = Some(PendingApproval {
            request,
            editor,
            reply,
            _events: events,
        });
        self.dump();
        cx.notify();
    }

    fn answer(&mut self, run: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.approval.take() else {
            return;
        };
        let text = pending.editor.read(cx).text().to_owned();
        let approval = if run && !text.trim().is_empty() {
            Approval::Approve(text)
        } else {
            Approval::Deny
        };
        let _ = pending.reply.send(approval);
        window.focus(&self.input.read(cx).focus_handle());
        self.dump();
        cx.notify();
    }

    /// Writes the conversation to `DUSKTERM_TEST_AI_DUMP` for real-key flows.
    fn dump(&self) {
        let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_AI_DUMP") else {
            return;
        };
        let mut out: Vec<String> = self
            .lines
            .iter()
            .map(|line| {
                let who = match line.speaker {
                    Speaker::User => "user",
                    Speaker::Assistant => "assistant",
                    Speaker::Notice => "notice",
                };
                format!("{who}: {}", line.text.replace('\n', "\\n"))
            })
            .collect();
        if let Some(pending) = &self.approval {
            out.push(format!("approval: {}", pending.request.text));
        }
        out.push(format!("busy={}", self.busy));
        let _ = std::fs::write(path, out.join("\n"));
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && self.approval.is_none() {
            let _ = window;
            cx.emit(AiChatEvent::Close);
        }
    }

    fn render_approval(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let pending = self.approval.as_ref()?;
        let theme = self.theme;
        let request = &pending.request;
        let remote = request.host.is_some() || request.production;
        let warn = rgb(theme.ansi[1]);
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.6);
        let location = match (&request.pane, &request.host) {
            (Some(pane), Some(host)) => format!("{} {pane} \u{2022} {host}", tr("Pane")),
            (Some(pane), None) => format!("{} {pane} \u{2022} {}", tr("Pane"), tr("this computer")),
            (None, _) => String::new(),
        };
        let button = |id: &'static str, label: &str, primary: bool| {
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded(px(4.0))
                .cursor_pointer()
                .when(primary, |button| {
                    button
                        .bg(rgb(theme.selection_bg))
                        .text_color(rgb(theme.selection_fg))
                })
                .when(!primary, |button| {
                    button.bg(Hsla::from(rgb(theme.foreground)).opacity(0.08))
                })
                .child(tr(label).to_owned())
        };
        Some(
            div()
                .m_2()
                .p_3()
                .rounded(px(6.0))
                .border_1()
                .border_color(if remote { warn } else { rgb(theme.accent) })
                .bg(rgb(theme.panel))
                .flex()
                .flex_col()
                .gap_2()
                .child(div().font_weight(FontWeight::BOLD).child(format!(
                    "{}: {}",
                    tr("Approve"),
                    request.tool
                )))
                .child(
                    div()
                        .text_size(px(12.0))
                        .when(remote, |line| line.text_color(warn))
                        .when(!remote, |line| line.text_color(muted))
                        .child(location),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(request.policy_reason.clone()),
                )
                .when(request.display != request.text, |card| {
                    card.child(div().text_size(px(12.0)).text_color(warn).child(format!(
                        "{}: {}",
                        tr("Hidden characters"),
                        request.display
                    )))
                })
                .child(pending.editor.clone())
                .when(!request.rationale.is_empty(), |card| {
                    card.child(div().text_size(px(12.0)).text_color(muted).child(format!(
                        "{}: {}",
                        tr("Model's reason"),
                        request.rationale
                    )))
                })
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(button("ai-run", "Run", true).on_click(
                            cx.listener(|this, _, window, cx| this.answer(true, window, cx)),
                        ))
                        .child(button("ai-deny", "Deny", false).on_click(
                            cx.listener(|this, _, window, cx| this.answer(false, window, cx)),
                        )),
                ),
        )
    }
}

impl Render for AiChat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.6);
        let lines = self.lines.iter().map(|line| {
            let (label, color) = match line.speaker {
                Speaker::User => (tr("You"), rgb(theme.accent)),
                Speaker::Assistant => (tr("Assistant"), rgb(theme.violet)),
                Speaker::Notice => (tr("Notice"), rgb(theme.ansi[1])),
            };
            div()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(color)
                        .child(label.to_owned()),
                )
                .child(div().child(line.text.clone()))
        });
        div()
            .id("ai-chat")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .flex_col()
            .flex_none()
            .w(px(380.0))
            .h_full()
            .border_l_1()
            .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.1))
            .bg(rgb(theme.background))
            .text_color(rgb(theme.foreground))
            .font(gpui::font(dt_render::FONT_FAMILY))
            .text_size(px(13.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.1))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::BOLD)
                            .child(tr("AI assistant").to_owned()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .mr_2()
                            .child(self.model.clone()),
                    )
                    .child(
                        div()
                            .id("ai-close")
                            .cursor_pointer()
                            .px_1()
                            .child("\u{d7}")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(AiChatEvent::Close))),
                    ),
            )
            .child(
                div()
                    .id("ai-lines")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(lines)
                    .when(self.busy, |list| {
                        list.child(
                            div()
                                .px_3()
                                .text_color(muted)
                                .child(tr("Thinking…").to_owned()),
                        )
                    }),
            )
            .children(self.render_approval(cx))
            .child(div().p_2().child(self.input.clone()))
    }
}
