//! Tool calls. Every call passes through policy, approval, redaction and audit here.

use crate::audit::{AuditEntry, AuditLog};
use crate::policy::{ApprovalMode, CommandContext, Decision, blocked_keys, evaluate};
use crate::redact::Redactor;
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

const MAX_OUTPUT_CHARS: usize = 16_000;
const MAX_SCROLLBACK_LINES: usize = 2_000;
const OPEN_TAG: &str = "<untrusted-terminal-output>";
const CLOSE_TAG: &str = "</untrusted-terminal-output>";

/// A request from the model.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ToolCall {
    ListPanes,
    ReadScreen {
        pane: String,
    },
    ReadScrollback {
        pane: String,
        start: usize,
        count: usize,
    },
    ReadLastCommandOutput {
        pane: String,
    },
    RunCommand {
        pane: String,
        command: String,
        timeout_secs: u64,
    },
    OpenTab {
        profile: String,
    },
    SendKeys {
        pane: String,
        keys: String,
    },
}

/// What the model may know about a pane.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaneInfo {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub host: Option<String>,
    pub cwd: Option<String>,
    pub shell: Option<String>,
    pub production: bool,
}

/// Result of a finished command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandResult {
    pub output: String,
    pub exit_code: Option<i32>,
    /// The shell has no integration, so completion was detected with a marker.
    pub used_marker_fallback: bool,
}

/// The terminal side of the tools.
pub trait TerminalHost {
    fn panes(&self) -> Vec<PaneInfo>;
    /// # Errors
    /// Returns a message if the pane cannot be read.
    fn read_screen(&self, pane: &str) -> Result<String, String>;
    /// # Errors
    /// Returns a message if the pane cannot be read.
    fn read_scrollback(&self, pane: &str, start: usize, count: usize) -> Result<String, String>;
    /// # Errors
    /// Returns a message if the pane has no finished command.
    fn read_last_output(&self, pane: &str) -> Result<CommandResult, String>;
    /// # Errors
    /// Returns a message if the command cannot run.
    fn run_command(
        &mut self,
        pane: &str,
        command: &str,
        timeout_secs: u64,
    ) -> Result<CommandResult, String>;
    /// # Errors
    /// Returns a message if the tab cannot open.
    fn open_tab(&mut self, profile: &str) -> Result<String, String>;
    /// # Errors
    /// Returns a message if the keys cannot be sent.
    fn send_keys(&mut self, pane: &str, keys: &str) -> Result<(), String>;
}

/// What the approval dialog shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovalRequest {
    pub tool: String,
    pub pane: Option<String>,
    /// Remote host, highlighted by the dialog.
    pub host: Option<String>,
    pub production: bool,
    /// The exact text, editable by the user.
    pub text: String,
    /// `text` with control and invisible characters shown as escapes. Dialogs must show this.
    pub display: String,
    /// The model's stated reason. It is not trusted.
    pub rationale: String,
    pub policy_reason: String,
}

/// The user's answer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Approval {
    /// Run this text, which the user may have edited.
    Approve(String),
    Deny,
}

/// Asks the user.
pub trait Approver {
    fn approve(&mut self, request: &ApprovalRequest) -> Approval;
}

/// Result returned to the model.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

/// Runs tool calls under the safety rules.
pub struct ToolRunner<H, A> {
    host: H,
    approver: A,
    mode: ApprovalMode,
    allowlist: Vec<String>,
    redactor: Redactor,
    audit: AuditLog,
    /// Panes the user shared for the current turn.
    shared: HashSet<String>,
}

fn visible(text: &str) -> String {
    text.chars()
        .map(|c| {
            let hidden = c.is_control()
                || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
            if hidden { c.escape_unicode().to_string() } else { c.to_string() }
        })
        .collect()
}

fn fence_tags() -> Option<&'static Regex> {
    static PATTERN: OnceLock<Option<Regex>> = OnceLock::new();
    PATTERN
        .get_or_init(|| Regex::new(r"(?i)<\s*/?\s*untrusted-terminal-output[^>]*>").ok())
        .as_ref()
}

fn tail(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().skip(count - limit).collect();
    format!("[{} earlier characters omitted]\n{kept}", count - limit)
}

fn refused(text: impl Into<String>) -> ToolResult {
    ToolResult {
        text: text.into(),
        is_error: true,
    }
}

impl<H: TerminalHost, A: Approver> ToolRunner<H, A> {
    pub fn new(
        host: H,
        approver: A,
        mode: ApprovalMode,
        allowlist: Vec<String>,
        redactor: Redactor,
        audit: AuditLog,
    ) -> Self {
        Self {
            host,
            approver,
            mode,
            allowlist,
            redactor,
            audit,
            shared: HashSet::new(),
        }
    }

    /// Lets the model read a pane until [`ToolRunner::end_turn`]. Call it on a user action only.
    pub fn share_pane(&mut self, pane: &str) {
        self.shared.insert(pane.to_owned());
    }

    /// Ends the sharing of the current turn.
    pub fn end_turn(&mut self) {
        self.shared.clear();
    }

    /// Records a call. Returns false if it could not be written.
    fn log(&mut self, tool: &str, pane: Option<&PaneInfo>, decision: &str, detail: &str) -> bool {
        let entry = AuditEntry {
            tool: tool.to_owned(),
            pane: pane.map(|info| info.id.clone()),
            host: pane.map(|info| info.host.clone().unwrap_or_else(|| "local".to_owned())),
            decision: decision.to_owned(),
            detail: detail.to_owned(),
        };
        match self.audit.record(&entry) {
            Ok(()) => true,
            Err(error) => {
                tracing::error!(%error, "could not write the AI audit log");
                false
            }
        }
    }

    fn pane(&self, id: &str) -> Option<PaneInfo> {
        self.host.panes().into_iter().find(|pane| pane.id == id)
    }

    /// Wraps terminal text as data, so the model can tell it from instructions.
    fn fence(&self, text: &str) -> String {
        let redacted = self.redactor.redact(text);
        let clean = fence_tags().map_or_else(
            || redacted.replace('<', "[lt]"),
            |tags| tags.replace_all(&redacted, "[tag removed]").into_owned(),
        );
        format!(
            "{OPEN_TAG}\n{}\n{CLOSE_TAG}",
            tail(&clean, MAX_OUTPUT_CHARS)
        )
    }

    fn context(&self, pane: &PaneInfo) -> CommandContext {
        CommandContext {
            mode: self.mode,
            allowlist: self.allowlist.clone(),
            production: pane.production,
        }
    }

    /// Keys are checked after line editing, because control keys are their normal content.
    fn classify(&self, text: &str, pane: &PaneInfo, keys: bool) -> Decision {
        if keys {
            return blocked_keys(text).map_or_else(
                || Decision::Ask("typing into a terminal always needs approval".to_owned()),
                Decision::Blocked,
            );
        }
        evaluate(text, &self.context(pane))
    }

    /// Applies policy and approval. Returns the exact text to run.
    fn authorize(
        &mut self,
        tool: &str,
        pane: &PaneInfo,
        text: &str,
        rationale: &str,
        keys: bool,
    ) -> Result<String, ToolResult> {
        let reason = match self.classify(text, pane, keys) {
            Decision::Blocked(reason) => {
                self.log(tool, Some(pane), "blocked", text);
                return Err(refused(format!("Blocked by the safety policy: {reason}")));
            }
            Decision::Allow => {
                if !self.log(tool, Some(pane), "allowed", text) {
                    return Err(refused("Not run: the audit log cannot be written."));
                }
                return Ok(text.to_owned());
            }
            Decision::Ask(reason) => reason,
        };
        let request = ApprovalRequest {
            tool: tool.to_owned(),
            pane: Some(pane.id.clone()),
            host: pane.host.clone(),
            production: pane.production,
            text: text.to_owned(),
            display: visible(text),
            rationale: visible(&self.redactor.redact(rationale)),
            policy_reason: reason,
        };
        match self.approver.approve(&request) {
            Approval::Deny => {
                self.log(tool, Some(pane), "denied", text);
                Err(refused("The user denied this action."))
            }
            Approval::Approve(edited) => {
                // The user may have changed the text, and the blocklist has no override.
                if let Decision::Blocked(reason) = self.classify(&edited, pane, keys) {
                    self.log(tool, Some(pane), "blocked", &edited);
                    return Err(refused(format!("Blocked by the safety policy: {reason}")));
                }
                if !self.log(tool, Some(pane), "approved", &edited) {
                    return Err(refused("Not run: the audit log cannot be written."));
                }
                Ok(edited)
            }
        }
    }

    fn known_pane(&mut self, tool: &str, id: &str) -> Result<PaneInfo, ToolResult> {
        self.pane(id).ok_or_else(|| {
            self.log(tool, None, "refused", &format!("unknown pane {id}"));
            refused(format!("There is no pane {id}."))
        })
    }

    fn read(
        &mut self,
        tool: &str,
        id: &str,
        read: impl FnOnce(&H) -> Result<String, String>,
    ) -> ToolResult {
        let pane = match self.known_pane(tool, id) {
            Ok(pane) => pane,
            Err(result) => return result,
        };
        if let Err(result) = self.check_shared(tool, &pane) {
            return result;
        }
        match read(&self.host) {
            Ok(text) => ToolResult {
                text: self.fence(&text),
                is_error: false,
            },
            Err(error) => refused(self.redactor.redact(&error)),
        }
    }

    /// Terminal content leaves the machine only after a user action.
    fn check_shared(&mut self, tool: &str, pane: &PaneInfo) -> Result<(), ToolResult> {
        if !self.shared.contains(&pane.id) {
            self.log(tool, Some(pane), "refused", "pane not shared");
            return Err(refused(
                "The user has not shared this pane in this request.",
            ));
        }
        if self.log(tool, Some(pane), "read", "") {
            Ok(())
        } else {
            Err(refused("Not read: the audit log cannot be written."))
        }
    }

    fn describe(&self, result: &CommandResult) -> String {
        let code = result
            .exit_code
            .map_or_else(|| "unknown".to_owned(), |code| code.to_string());
        let note = if result.used_marker_fallback {
            "\nNote: no shell integration, completion is approximate."
        } else {
            ""
        };
        format!("Exit code: {code}{note}\n{}", self.fence(&result.output))
    }

    /// Runs one call.
    #[allow(clippy::too_many_lines, reason = "one flat dispatch over the tools")]
    pub fn run(&mut self, call: &ToolCall, rationale: &str) -> ToolResult {
        match call {
            ToolCall::ListPanes => {
                self.log("list_panes", None, "read", "");
                // JSON escaping keeps a crafted title from forging another row.
                let rows: Vec<serde_json::Value> = self
                    .host
                    .panes()
                    .iter()
                    .map(|pane| {
                        serde_json::json!({
                            "id": pane.id,
                            "title": pane.title,
                            "type": pane.kind,
                            "host": pane.host.as_deref().unwrap_or("local"),
                            "cwd": pane.cwd,
                            "shell": pane.shell,
                        })
                    })
                    .collect();
                let text = serde_json::to_string(&rows).unwrap_or_default();
                ToolResult {
                    text: self.fence(&text),
                    is_error: false,
                }
            }
            ToolCall::ReadScreen { pane } => {
                let id = pane.clone();
                self.read("read_screen", pane, move |host| host.read_screen(&id))
            }
            ToolCall::ReadScrollback { pane, start, count } => {
                let (id, start, count) = (pane.clone(), *start, (*count).min(MAX_SCROLLBACK_LINES));
                self.read("read_scrollback", pane, move |host| {
                    host.read_scrollback(&id, start, count)
                })
            }
            ToolCall::ReadLastCommandOutput { pane } => {
                let info = match self.known_pane("read_last_command_output", pane) {
                    Ok(info) => info,
                    Err(result) => return result,
                };
                if let Err(result) = self.check_shared("read_last_command_output", &info) {
                    return result;
                }
                match self.host.read_last_output(pane) {
                    Ok(result) => ToolResult {
                        text: self.describe(&result),
                        is_error: false,
                    },
                    Err(error) => refused(self.redactor.redact(&error)),
                }
            }
            ToolCall::RunCommand {
                pane,
                command,
                timeout_secs,
            } => {
                let info = match self.known_pane("run_command", pane) {
                    Ok(info) => info,
                    Err(result) => return result,
                };
                let text = match self.authorize("run_command", &info, command, rationale, false) {
                    Ok(text) => text,
                    Err(result) => return result,
                };
                match self.host.run_command(pane, &text, *timeout_secs) {
                    Ok(result) => ToolResult {
                        text: self.describe(&result),
                        is_error: false,
                    },
                    Err(error) => refused(self.redactor.redact(&error)),
                }
            }
            ToolCall::SendKeys { pane, keys } => {
                let info = match self.known_pane("send_keys", pane) {
                    Ok(info) => info,
                    Err(result) => return result,
                };
                let text = match self.authorize("send_keys", &info, keys, rationale, true) {
                    Ok(text) => text,
                    Err(result) => return result,
                };
                match self.host.send_keys(pane, &text) {
                    Ok(()) => ToolResult {
                        text: "Keys sent.".to_owned(),
                        is_error: false,
                    },
                    Err(error) => refused(self.redactor.redact(&error)),
                }
            }
            ToolCall::OpenTab { profile } => {
                let request = ApprovalRequest {
                    tool: "open_tab".to_owned(),
                    pane: None,
                    host: None,
                    production: false,
                    text: profile.clone(),
                    display: visible(profile),
                    rationale: visible(&self.redactor.redact(rationale)),
                    policy_reason: "opening a tab starts a profile".to_owned(),
                };
                match self.approver.approve(&request) {
                    Approval::Deny => {
                        self.log("open_tab", None, "denied", profile);
                        refused("The user denied this action.")
                    }
                    Approval::Approve(chosen) => {
                        if !self.log("open_tab", None, "approved", &chosen) {
                            return refused("Not opened: the audit log cannot be written.");
                        }
                        match self.host.open_tab(&chosen) {
                            Ok(id) => ToolResult {
                                text: format!("Opened pane {id}."),
                                is_error: false,
                            },
                            Err(error) => refused(self.redactor.redact(&error)),
                        }
                    }
                }
            }
        }
    }
}
