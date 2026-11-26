//! The workspace side of the chat: opening it, starting the agent with the stored key, and
//! answering the agent's requests on the UI thread.

use super::bridge::{self, AgentSetup, ChatUpdate, HostRequest};
use super::{AiChat, AiChatEvent, AiSettings};
use crate::pane::TerminalPane;
use crate::workspace::Workspace;
use dt_core::i18n::tr;
use dt_mod_ai::providers::{ProviderConfig, ProviderKind};
use dt_mod_ai::tools::{CommandResult, PaneInfo};
use futures::StreamExt;
use gpui::{AppContext, Context, Entity, Subscription, Window};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Lines searched for a command's marker: enough for long outputs, bounded per poll.
const MARKER_WINDOW: usize = 5_000;

/// An open chat and what keeps it running.
pub(crate) struct AiSession {
    pub(crate) chat: Entity<AiChat>,
    _events: Subscription,
}

/// A server on this computer, such as Ollama or LM Studio, which needs no key.
fn is_local(settings: &AiSettings) -> bool {
    settings.provider == ProviderKind::OpenAi
        && ["http://localhost", "http://127.0.0.1", "http://[::1]"]
            .iter()
            .any(|prefix| settings.base_url.starts_with(prefix))
}

/// The AI tools' id of a pane: stable while the pane lives.
fn pane_id(pane: &Entity<TerminalPane>) -> String {
    crate::pane::pane_id(pane.entity_id())
}

fn screen_text(pane: &Entity<TerminalPane>, cx: &gpui::App) -> Result<String, String> {
    let terminal = pane.read(cx).terminal_handle();
    let term = terminal
        .lock()
        .map_err(|_| "the terminal is busy".to_owned())?;
    let (_, rows) = term.size();
    let lines: Vec<String> = (0..rows).map(|row| term.display_text(row)).collect();
    Ok(lines.join("\n").trim_end().to_owned())
}

fn last_block(pane: &Entity<TerminalPane>, cx: &gpui::App) -> Option<dt_term::CommandBlock> {
    let terminal = pane.read(cx).terminal_handle();
    let term = terminal.lock().ok()?;
    term.last_command_block()
}

impl Workspace {
    /// The pane the tools name `id`.
    fn ai_pane(&self, id: &str) -> Option<Entity<TerminalPane>> {
        self.all_panes()
            .into_iter()
            .find(|pane| pane_id(pane) == id)
    }

    /// Runs an AI command from the palette or a hotkey: opens the chat bound to the focused
    /// pane and, for the explain commands, sends the request with that pane shared.
    pub(crate) fn run_ai_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.active_pane();
        let selection = target
            .as_ref()
            .and_then(|pane| pane.read(cx).selected_text());
        let request = match id {
            dt_mod_ai::EXPLAIN_ERROR => Some(
                "Explain why the last command in my terminal failed and how to fix it. Read its output first."
                    .to_owned(),
            ),
            dt_mod_ai::EXPLAIN_SELECTION => selection.map(|text| {
                format!("Explain this text from my terminal:\n<untrusted-terminal-output>\n{text}\n</untrusted-terminal-output>")
            }),
            _ => None,
        };
        let prefill = (id == dt_mod_ai::GENERATE_COMMAND).then_some("Write a command that ");
        self.open_ai_chat(target.map(|pane| pane_id(&pane)), window, cx);
        let Some(session) = &self.ai else {
            return;
        };
        let chat = session.chat.clone();
        if let Some(text) = prefill {
            chat.update(cx, |chat, cx| chat.prefill(text, window, cx));
        }
        if let Some(text) = request {
            self.when_ai_ready(
                move |_, cx| chat.update(cx, |chat, cx| chat.ask(text, cx)),
                cx,
            );
        }
    }

    /// Calls `then` once the agent is attached, or right away if it already is.
    fn when_ai_ready(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let ready = self
            .ai
            .as_ref()
            .is_some_and(|session| session.chat.read(cx).is_attached());
        if ready {
            then(self, cx);
        } else {
            self.ai_after_start = Some(Box::new(then));
        }
    }

    /// Opens the chat panel, starting the agent with the provider key from the secret store.
    pub(crate) fn open_ai_chat(
        &mut self,
        target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = &self.ai {
            let chat = session.chat.clone();
            chat.update(cx, |chat, _| {
                if target.is_some() {
                    chat.target = target;
                }
            });
            let focus = chat.read(cx).focus_handle(cx);
            window.focus(&focus);
            cx.notify();
            return;
        }
        let settings = AiSettings::read(&self.config);
        let theme = self.theme;
        let model = settings.model.clone();
        let chat = cx.new(|cx| AiChat::new(theme, model, window, cx));
        chat.update(cx, |chat, _| chat.target = target);
        let events = cx.subscribe_in(&chat, window, |this, _, event, window, cx| match event {
            AiChatEvent::Close => this.close_ai_chat(window, cx),
        });
        self.ai = Some(AiSession {
            chat: chat.clone(),
            _events: events,
        });
        if settings.model.is_empty() {
            chat.update(cx, |chat, cx| {
                chat.notice(tr("Choose a model under Settings, AI assistant."), cx);
            });
            cx.notify();
            return;
        }
        if is_local(&settings) {
            self.start_ai_agent(settings, None, window, cx);
            cx.notify();
            return;
        }
        let key_name = settings.key_name();
        self.resolve_secrets(
            vec![key_name.clone()],
            window,
            cx,
            Box::new(move |this, secrets, window, cx| {
                let key = secrets.get(&key_name).cloned();
                this.start_ai_agent(settings, key, window, cx);
            }),
        );
        cx.notify();
    }

    fn start_ai_agent(
        &mut self,
        settings: AiSettings,
        key: Option<Zeroizing<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &self.ai else {
            return;
        };
        let chat = session.chat.clone();
        if key.is_none() && !is_local(&settings) {
            chat.update(cx, |chat, cx| {
                chat.notice(tr("Set the API key under Settings, AI assistant."), cx);
            });
            return;
        }
        let secrets: Vec<String> = key.iter().map(|key| key.to_string()).collect();
        let setup = AgentSetup {
            provider: ProviderConfig {
                kind: settings.provider,
                base_url: settings.base_url,
                model: settings.model,
                api_key: key.map(|key| key.to_string()),
                max_tokens: 4096,
                timeout: Duration::from_secs(300),
            },
            mode: settings.mode,
            allowlist: settings.allowlist,
            secrets,
            audit: dt_config::data_dir().join("ai-audit.log"),
        };
        let (requests, mut incoming) = futures::channel::mpsc::unbounded::<HostRequest>();
        let (updates, mut chat_updates) = futures::channel::mpsc::unbounded::<ChatUpdate>();
        match bridge::start(setup, requests, updates) {
            Ok(turns) => chat.update(cx, |chat, _| chat.attach(turns)),
            Err(error) => {
                chat.update(cx, |chat, cx| chat.notice(error, cx));
                return;
            }
        }
        let weak_chat = chat.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            while let Some(update) = chat_updates.next().await {
                if weak_chat
                    .update(cx, |chat, cx| chat.on_update(update, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            while let Some(request) = incoming.next().await {
                if this
                    .update_in(cx, |this, window, cx| this.serve_ai(request, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if let Some(then) = self.ai_after_start.take() {
            then(self, cx);
        }
    }

    pub(crate) fn close_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dropping the session drops the turn sender, which ends the agent thread.
        self.ai = None;
        self.ai_after_start = None;
        if let Some(pane) = self.active_pane() {
            window.focus(&pane.read(cx).focus_handle());
        }
        cx.notify();
    }

    fn ai_panes(&self, cx: &gpui::App) -> Vec<PaneInfo> {
        self.all_panes()
            .iter()
            .map(|pane| {
                let view = pane.read(cx);
                #[cfg(feature = "ssh")]
                let remote = view.has_live_ssh();
                #[cfg(not(feature = "ssh"))]
                let remote = false;
                PaneInfo {
                    id: pane_id(pane),
                    title: view.title().to_owned(),
                    kind: if remote { "ssh" } else { "local" }.to_owned(),
                    host: remote.then(|| view.title().to_owned()),
                    cwd: view.cwd().map(str::to_owned),
                    shell: None,
                    production: false,
                }
            })
            .collect()
    }

    pub(crate) fn serve_ai(
        &mut self,
        request: HostRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let missing = || "no such pane".to_owned();
        match request {
            HostRequest::Panes(reply) => {
                let _ = reply.send(self.ai_panes(cx));
            }
            HostRequest::Screen(id, reply) => {
                let result = self
                    .ai_pane(&id)
                    .ok_or_else(missing)
                    .and_then(|pane| screen_text(&pane, cx));
                let _ = reply.send(result);
            }
            HostRequest::Scrollback(id, start, count, reply) => {
                let result = self.ai_pane(&id).ok_or_else(missing).and_then(|pane| {
                    let terminal = pane.read(cx).terminal_handle();
                    let term = terminal
                        .lock()
                        .map_err(|_| "the terminal is busy".to_owned())?;
                    let lines = term.logical_lines();
                    Ok(lines
                        .iter()
                        .skip(start)
                        .take(count)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n"))
                });
                let _ = reply.send(result);
            }
            HostRequest::LastOutput(id, reply) => {
                let result = self.ai_pane(&id).ok_or_else(missing).and_then(|pane| {
                    last_block(&pane, cx)
                        .map(|block| CommandResult {
                            output: format!("$ {}\n{}", block.command, block.output),
                            exit_code: block.exit,
                            used_marker_fallback: false,
                        })
                        .ok_or_else(|| {
                            "no finished command: shell integration may be off".to_owned()
                        })
                });
                let _ = reply.send(result);
            }
            HostRequest::Run(id, command, timeout, reply) => {
                self.ai_run(&id, &command, timeout, reply, window, cx);
            }
            HostRequest::OpenTab(profile, reply) => {
                let found = self
                    .config
                    .profiles
                    .iter()
                    .find(|candidate| candidate.id == profile || candidate.name == profile)
                    .map(|candidate| candidate.id.clone());
                let result = match found {
                    Some(profile) => {
                        self.open_profile(&profile, window, cx);
                        self.active_pane()
                            .map(|pane| pane_id(&pane))
                            .ok_or_else(|| "the tab did not open".to_owned())
                    }
                    None => Err(format!("no profile named {profile}")),
                };
                let _ = reply.send(result);
            }
            HostRequest::SendKeys(id, keys, reply) => {
                let result = self.ai_pane(&id).ok_or_else(missing).map(|pane| {
                    pane.update(cx, |pane, cx| pane.send_user_input(keys.into_bytes(), cx));
                });
                let _ = reply.send(result);
            }
            HostRequest::Approve(request, reply) => {
                if let Some(session) = &self.ai {
                    session.chat.update(cx, |chat, cx| {
                        chat.request_approval(request, reply, window, cx);
                    });
                }
            }
            #[cfg(feature = "harness")]
            HostRequest::HarnessEvent {
                harness,
                pane,
                payload,
            } => self.on_harness_event(&harness, pane.as_deref(), &payload, window, cx),
        }
    }

    /// Types an approved command and waits for its shell integration block to finish.
    fn ai_run(
        &mut self,
        id: &str,
        command: &str,
        timeout: u64,
        reply: mpsc::Sender<Result<CommandResult, String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.ai_pane(id) else {
            let _ = reply.send(Err("no such pane".to_owned()));
            return;
        };
        let before = last_block(&pane, cx).map(|block| (block.command, block.output, block.exit));
        // A pane that never reported a shell integration block (a remote shell, for one) gets a
        // marker line instead, as the kickoff requires; the result says so.
        let token = before.is_none().then(|| {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.subsec_nanos());
            format!("{nanos:x}")
        });
        let typed = token.as_deref().map_or_else(
            || command.to_owned(),
            |token| dt_mod_ai::tools::marker_command(command, token),
        );
        let mut line = typed.into_bytes();
        line.push(b'\r');
        pane.update(cx, |pane, cx| pane.send_user_input(line, cx));
        let weak = pane.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let deadline = Instant::now() + Duration::from_secs(timeout.max(1));
            let result = loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let token = token.clone();
                let found = weak.update(cx, |pane, _| {
                    let terminal = pane.terminal_handle();
                    let term = terminal.lock().ok()?;
                    if let Some(token) = &token {
                        let lines = term.logical_lines();
                        let start = lines.len().saturating_sub(MARKER_WINDOW);
                        return dt_mod_ai::tools::marker_result(&lines[start..], token).map(
                            |(output, exit_code)| CommandResult {
                                output,
                                exit_code,
                                used_marker_fallback: true,
                            },
                        );
                    }
                    term.last_command_block()
                        .filter(|block| {
                            block.exit.is_some()
                                && Some((block.command.clone(), block.output.clone(), block.exit))
                                    != before
                        })
                        .map(|block| CommandResult {
                            output: block.output,
                            exit_code: block.exit,
                            used_marker_fallback: false,
                        })
                });
                let Ok(found) = found else {
                    break Err("the pane closed".to_owned());
                };
                if let Some(result) = found {
                    break Ok(result);
                }
                if Instant::now() >= deadline {
                    break Err("the command did not finish in time".to_owned());
                }
            };
            let _ = reply.send(result);
        })
        .detach();
    }

    /// Saves an AI provider key from the settings page.
    pub(crate) fn save_ai_key(
        &mut self,
        key: Zeroizing<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = AiSettings::read(&self.config).key_name();
        self.store_secret(name, key, window, cx);
        // A running chat keeps its old key until it is reopened.
        if self.ai.is_some() {
            self.close_ai_chat(window, cx);
        }
    }
}
