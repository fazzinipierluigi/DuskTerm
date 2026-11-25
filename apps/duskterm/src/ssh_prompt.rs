//! Tabby's keyboard-interactive prompt: a server question the saved password cannot answer,
//! such as a one-time code, is asked in the palette with the server's own text. Connections
//! send their questions from their threads; they are asked one at a time.

use crate::palette::PaletteKind;
use crate::workspace::Workspace;
use dt_mod_ssh::{PromptReply, PromptRequest, Prompter, prompt_reply};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{Context, Window};
use std::collections::VecDeque;
use std::sync::Arc;
use zeroize::Zeroizing;

/// A question from a connection and where its answers go.
pub(crate) struct PromptAsk {
    request: PromptRequest,
    reply: PromptReply,
}

/// The questions waiting, and the one being asked with the answers so far.
#[derive(Default)]
pub(crate) struct PromptState {
    sender: Option<UnboundedSender<PromptAsk>>,
    queue: VecDeque<PromptAsk>,
    current: Option<(PromptAsk, Vec<Zeroizing<String>>)>,
}

impl Workspace {
    /// The prompter connections use; the first call starts listening for their questions.
    pub(crate) fn ssh_prompter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Prompter {
        let sender = if let Some(sender) = &self.ssh_prompt.sender {
            sender.clone()
        } else {
            let (sender, mut asks) = unbounded::<PromptAsk>();
            cx.spawn_in(window, async move |this, cx| {
                while let Some(ask) = asks.next().await {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.ssh_prompt.queue.push_back(ask);
                        if this.ssh_prompt.current.is_none() {
                            this.next_ssh_prompt(window, cx);
                        }
                    });
                }
            })
            .detach();
            self.ssh_prompt.sender = Some(sender.clone());
            sender
        };
        Arc::new(move |request| {
            let (reply, answers) = prompt_reply();
            // A closed window drops the sender: the reply is dropped and the login cancelled.
            let _ = sender.unbounded_send(PromptAsk { request, reply });
            answers
        })
    }

    /// Asks the next prompt of the current question, or starts the next question.
    fn next_ssh_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ssh_prompt.current.is_none() {
            let Some(ask) = self.ssh_prompt.queue.pop_front() else {
                return;
            };
            self.ssh_prompt.current = Some((ask, Vec::new()));
        }
        let Some((ask, answers)) = &self.ssh_prompt.current else {
            return;
        };
        let Some((text, echo)) = ask.request.prompts.get(answers.len()).cloned() else {
            return;
        };
        let instructions = ask.request.instructions.trim();
        let text = if instructions.is_empty() {
            text.trim().to_owned()
        } else {
            format!("{instructions} — {}", text.trim())
        };
        let kind = if echo {
            PaletteKind::SshPromptShown
        } else {
            PaletteKind::SshPrompt
        };
        self.open_overlay(kind, Vec::new(), String::new(), window, cx);
        if let Some((palette, _)) = &self.overlay {
            palette.update(cx, |palette, cx| {
                palette.prompt = Some(text);
                cx.notify();
            });
        }
    }

    /// One answer typed; the reply leaves once every prompt of the question has one.
    pub(crate) fn on_ssh_prompt_answer(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((ask, answers)) = self.ssh_prompt.current.as_mut() else {
            return;
        };
        answers.push(Zeroizing::new(text.to_owned()));
        if answers.len() >= ask.request.prompts.len()
            && let Some((ask, answers)) = self.ssh_prompt.current.take()
        {
            let _ = ask.reply.send(Some(answers));
        }
        self.next_ssh_prompt(window, cx);
    }

    /// Escape cancels the question, and so the login.
    pub(crate) fn on_ssh_prompt_dismissed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((ask, _)) = self.ssh_prompt.current.take() {
            let _ = ask.reply.send(None);
        }
        self.next_ssh_prompt(window, cx);
    }
}
