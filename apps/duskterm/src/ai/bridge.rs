//! The agent runs on its own thread and reaches the terminal through the UI thread: every
//! read, command and approval is a request answered there. The thread exists only while a chat
//! is open.

use dt_mod_ai::agent::{Agent, AgentLimits, TurnEnd};
use dt_mod_ai::audit::AuditLog;
use dt_mod_ai::policy::ApprovalMode;
use dt_mod_ai::providers::{HttpProvider, ProviderConfig};
use dt_mod_ai::redact::Redactor;
use dt_mod_ai::tools::{
    Approval, ApprovalRequest, Approver, CommandResult, PaneInfo, TerminalHost, ToolRunner,
};
use futures::channel::mpsc::UnboundedSender;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

/// What the agent thread asks of the UI thread. Each carries where to send the answer.
pub(crate) enum HostRequest {
    Panes(mpsc::Sender<Vec<PaneInfo>>),
    Screen(String, mpsc::Sender<Result<String, String>>),
    Scrollback(String, usize, usize, mpsc::Sender<Result<String, String>>),
    LastOutput(String, mpsc::Sender<Result<CommandResult, String>>),
    Run(
        String,
        String,
        u64,
        mpsc::Sender<Result<CommandResult, String>>,
    ),
    OpenTab(String, mpsc::Sender<Result<String, String>>),
    SendKeys(String, String, mpsc::Sender<Result<(), String>>),
    Approve(ApprovalRequest, mpsc::Sender<Approval>),
    /// A hook payload `duskterm harness-event` forwarded: harness id, pane id, payload.
    #[cfg(feature = "harness")]
    #[cfg_attr(
        not(any(unix, windows)),
        allow(dead_code, reason = "no MCP listener on this system")
    )]
    HarnessEvent {
        harness: String,
        pane: Option<String>,
        payload: String,
    },
}

/// What the chat shows while a turn runs.
pub(crate) enum ChatUpdate {
    Text(String),
    Done(Result<TurnEnd, String>),
}

/// One user request and the panes the user shares with it.
pub(crate) struct Turn {
    pub text: String,
    pub share: Vec<String>,
}

/// How long a read may take before the agent gives up on the UI thread.
const READ_TIMEOUT: Duration = Duration::from_secs(15);
/// Approvals wait for the user, but not forever.
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(600);

pub(crate) struct ChannelHost {
    requests: UnboundedSender<HostRequest>,
}

fn ask<T>(
    requests: &UnboundedSender<HostRequest>,
    build: impl FnOnce(mpsc::Sender<T>) -> HostRequest,
    timeout: Duration,
) -> Result<T, String> {
    let (reply, answer) = mpsc::channel();
    requests
        .unbounded_send(build(reply))
        .map_err(|_| "the chat was closed".to_owned())?;
    answer
        .recv_timeout(timeout)
        .map_err(|_| "the terminal did not answer in time".to_owned())
}

impl TerminalHost for ChannelHost {
    fn panes(&self) -> Vec<PaneInfo> {
        ask(&self.requests, HostRequest::Panes, READ_TIMEOUT).unwrap_or_default()
    }

    fn read_screen(&self, pane: &str) -> Result<String, String> {
        ask(
            &self.requests,
            |reply| HostRequest::Screen(pane.to_owned(), reply),
            READ_TIMEOUT,
        )?
    }

    fn read_scrollback(&self, pane: &str, start: usize, count: usize) -> Result<String, String> {
        ask(
            &self.requests,
            |reply| HostRequest::Scrollback(pane.to_owned(), start, count, reply),
            READ_TIMEOUT,
        )?
    }

    fn read_last_output(&self, pane: &str) -> Result<CommandResult, String> {
        ask(
            &self.requests,
            |reply| HostRequest::LastOutput(pane.to_owned(), reply),
            READ_TIMEOUT,
        )?
    }

    fn run_command(
        &mut self,
        pane: &str,
        command: &str,
        timeout_secs: u64,
    ) -> Result<CommandResult, String> {
        ask(
            &self.requests,
            |reply| HostRequest::Run(pane.to_owned(), command.to_owned(), timeout_secs, reply),
            Duration::from_secs(timeout_secs.saturating_add(10)),
        )?
    }

    fn open_tab(&mut self, profile: &str) -> Result<String, String> {
        ask(
            &self.requests,
            |reply| HostRequest::OpenTab(profile.to_owned(), reply),
            READ_TIMEOUT,
        )?
    }

    fn send_keys(&mut self, pane: &str, keys: &str) -> Result<(), String> {
        ask(
            &self.requests,
            |reply| HostRequest::SendKeys(pane.to_owned(), keys.to_owned(), reply),
            READ_TIMEOUT,
        )?
    }
}

pub(crate) struct ChannelApprover {
    requests: UnboundedSender<HostRequest>,
}

impl Approver for ChannelApprover {
    fn approve(&mut self, request: &ApprovalRequest) -> Approval {
        ask(
            &self.requests,
            |reply| HostRequest::Approve(request.clone(), reply),
            APPROVAL_TIMEOUT,
        )
        .unwrap_or(Approval::Deny)
    }
}

/// The tools an MCP client uses, under the same rules as the chat: the terminal through the UI
/// thread, approvals asked there, redaction and the audit log.
#[cfg(feature = "mcp-server")]
#[cfg_attr(not(unix), allow(dead_code, reason = "no MCP listener on Windows yet"))]
pub(crate) type McpRunner = ToolRunner<ChannelHost, ChannelApprover>;

/// Builds an MCP client's runner and an approver for its read requests.
///
/// # Errors
/// When the audit log cannot be opened: no MCP client is served without it.
#[cfg(feature = "mcp-server")]
#[cfg_attr(not(unix), allow(dead_code, reason = "no MCP listener on Windows yet"))]
pub(crate) fn mcp_runner(
    requests: &UnboundedSender<HostRequest>,
    audit: &std::path::Path,
) -> Result<(McpRunner, impl Approver), String> {
    let env: Vec<(String, String)> = std::env::vars().collect();
    let redactor = Redactor::new(&[], &env);
    let audit = AuditLog::open(audit, redactor.clone()).map_err(|error| {
        dt_core::i18n::tr_with(
            "The MCP audit log cannot be opened: {error}",
            &[("error", &error.to_string())],
        )
    })?;
    let runner = ToolRunner::new(
        ChannelHost {
            requests: requests.clone(),
        },
        ChannelApprover {
            requests: requests.clone(),
        },
        ApprovalMode::AskAlways,
        Vec::new(),
        redactor,
        audit,
    );
    Ok((
        runner,
        ChannelApprover {
            requests: requests.clone(),
        },
    ))
}

/// Everything the agent thread needs.
pub(crate) struct AgentSetup {
    pub provider: ProviderConfig,
    pub mode: ApprovalMode,
    pub allowlist: Vec<String>,
    /// Values never sent to the provider, such as the API key.
    pub secrets: Vec<String>,
    pub audit: PathBuf,
}

/// Starts the agent thread. It ends when the returned sender is dropped.
///
/// # Errors
/// When the audit log cannot be opened: the chat never runs without it.
pub(crate) fn start(
    setup: AgentSetup,
    requests: UnboundedSender<HostRequest>,
    updates: UnboundedSender<ChatUpdate>,
) -> Result<mpsc::Sender<Turn>, String> {
    let env: Vec<(String, String)> = std::env::vars().collect();
    let redactor = Redactor::new(&setup.secrets, &env);
    let audit = AuditLog::open(&setup.audit, redactor.clone()).map_err(|error| {
        dt_core::i18n::tr_with(
            "The AI audit log cannot be opened: {error}",
            &[("error", &error.to_string())],
        )
    })?;
    let (turns, incoming) = mpsc::channel::<Turn>();
    std::thread::Builder::new()
        .name("ai-agent".to_owned())
        .spawn(move || {
            let runner = ToolRunner::new(
                ChannelHost {
                    requests: requests.clone(),
                },
                ChannelApprover { requests },
                setup.mode,
                setup.allowlist,
                redactor.clone(),
                audit,
            );
            let mut agent = Agent::new(
                HttpProvider::new(setup.provider),
                runner,
                redactor,
                AgentLimits::default(),
            );
            for turn in incoming {
                for pane in &turn.share {
                    agent.share_pane(pane);
                }
                let result = agent
                    .run_turn(&turn.text, &mut |text| {
                        let _ = updates.unbounded_send(ChatUpdate::Text(text.to_owned()));
                    })
                    .map_err(|error| error.to_string());
                let _ = updates.unbounded_send(ChatUpdate::Done(result));
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(turns)
}
