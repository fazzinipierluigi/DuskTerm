//! The mcp-server module in the app: a listener on the user's private unix socket while the
//! module is on, a thread per MCP client running the AI module's tools, and Tabby-style
//! approvals in the palette. Off, it has no thread and no socket.
//!
//! Windows has no listener yet (the bridge talks over a Unix socket), so the serving half is
//! compiled but unused there.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use super::bridge::{self, HostRequest};
use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;
use dt_core::i18n::tr;
use dt_mod_ai::tools::{Approval, ApprovalRequest, Approver, ToolCall};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{Context, Window};
use std::collections::{HashSet, VecDeque};
use std::io::BufReader;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

/// The listening socket; dropping it stops the listener and removes the socket.
pub(crate) struct McpListener {
    path: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Drop for McpListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the blocking accept so the thread sees `stop`.
        #[cfg(unix)]
        let _ = UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The listener, the requests it sends to the UI thread, and the approvals waiting.
#[derive(Default)]
pub(crate) struct McpState {
    listener: Option<McpListener>,
    incoming: Option<UnboundedReceiver<HostRequest>>,
    approvals: VecDeque<(ApprovalRequest, mpsc::Sender<Approval>)>,
    asking: bool,
    /// A start was tried while the module is on; it is not retried every frame.
    tried: bool,
}

/// Binds the socket in a directory only this user can open.
#[cfg(unix)]
fn bind(path: &PathBuf) -> std::io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    // A socket left by a crashed run is replaced; a live one refuses the connection test.
    if UnixStream::connect(path).is_err() {
        let _ = std::fs::remove_file(path);
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Serves one MCP client until it disconnects.
#[cfg(unix)]
fn serve_client(stream: UnixStream, requests: &UnboundedSender<HostRequest>) {
    let audit = dt_config::data_dir().join("mcp-audit.log");
    let (mut runner, mut approver) = match bridge::mcp_runner(requests, &audit) {
        Ok(parts) => parts,
        Err(error) => {
            tracing::warn!(%error, "MCP client refused");
            return;
        }
    };
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    let mut shared: HashSet<String> = HashSet::new();
    let mut call = |name: &str, args: &dt_mod_mcp_server::Value| -> dt_mod_mcp_server::ToolAnswer {
        let call = match ToolCall::from_parts(name, args) {
            Ok(call) => call,
            Err(error) => return (error, true),
        };
        // Reading a pane needs the user's yes once per client, as sharing a pane with the chat.
        let read = match &call {
            ToolCall::ReadScreen { pane }
            | ToolCall::ReadScrollback { pane, .. }
            | ToolCall::ReadLastCommandOutput { pane } => Some(pane.clone()),
            _ => None,
        };
        if let Some(pane) = read.filter(|pane| !shared.contains(pane)) {
            let request = ApprovalRequest {
                tool: name.to_owned(),
                pane: Some(pane.clone()),
                host: None,
                production: false,
                text: String::new(),
                display: format!("Let the MCP client read pane {pane}"),
                rationale: String::new(),
                policy_reason: String::new(),
            };
            if approver.approve(&request) == Approval::Deny {
                return ("The user did not share this pane.".to_owned(), true);
            }
            shared.insert(pane.clone());
            runner.share_pane(&pane);
        }
        let result = runner.run(&call, "requested by an MCP client");
        (result.text, result.is_error)
    };
    if let Err(error) = dt_mod_mcp_server::serve(BufReader::new(stream), writer, &mut call) {
        tracing::debug!(%error, "MCP client disconnected");
    }
}

impl Workspace {
    /// Starts or stops the listener to follow the module; cheap when nothing changes.
    pub(crate) fn sync_mcp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.module_enabled(dt_mod_mcp_server::ID);
        if !wanted {
            self.mcp.listener = None;
            self.mcp.tried = false;
            return;
        }
        // Another window of this app may own the socket already.
        if std::mem::replace(&mut self.mcp.tried, true) {
            return;
        }
        self.listen_mcp(window, cx);
    }

    /// Windows has no listener yet: the bridge and the app talk over a Unix socket.
    #[cfg(not(unix))]
    #[allow(clippy::unused_self, reason = "same signature as the Unix listener")]
    fn listen_mcp(&mut self, _: &mut Window, _: &mut Context<Self>) {
        tracing::warn!("the MCP server is not available on this system yet");
    }

    /// Binds the socket and serves each client on its own thread.
    #[cfg(unix)]
    fn listen_mcp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = dt_mod_mcp_server::socket_path();
        let listener = match bind(&path) {
            Ok(listener) => listener,
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "MCP server cannot listen");
                return;
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (requests, incoming) = unbounded::<HostRequest>();
        let stopped = stop.clone();
        let spawned = std::thread::Builder::new()
            .name("mcp-server".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let requests = requests.clone();
                    let _ = std::thread::Builder::new()
                        .name("mcp-client".to_owned())
                        .spawn(move || serve_client(stream, &requests));
                }
            });
        if spawned.is_err() {
            return;
        }
        self.mcp.listener = Some(McpListener { path, stop });
        self.mcp.incoming = Some(incoming);
        if let Some(mut incoming) = self.mcp.incoming.take() {
            cx.spawn_in(window, async move |this, cx| {
                while let Some(request) = incoming.next().await {
                    if this
                        .update_in(cx, |this, window, cx| this.serve_mcp(request, window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    /// Approvals are asked here, in the palette; everything else is the chat's own answer.
    fn serve_mcp(&mut self, request: HostRequest, window: &mut Window, cx: &mut Context<Self>) {
        match request {
            HostRequest::Approve(request, reply) => {
                self.mcp.approvals.push_back((request, reply));
                if !self.mcp.asking {
                    self.next_mcp_approval(window, cx);
                }
            }
            other => self.serve_ai(other, window, cx),
        }
    }

    fn next_mcp_approval(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((request, _)) = self.mcp.approvals.front() else {
            self.mcp.asking = false;
            return;
        };
        self.mcp.asking = true;
        let what = if request.text.is_empty() {
            request.display.clone()
        } else {
            format!("{}: {}", tr("Run"), request.display)
        };
        let pane = request
            .pane
            .as_deref()
            .map(|pane| format!("{} {pane}", tr("Pane")));
        // Deny comes first, so a stray Enter never approves.
        let items = vec![
            PaletteItem {
                id: String::new(),
                title: tr("Deny").to_owned(),
                detail: Some(what.clone()),
            },
            PaletteItem {
                id: "approve".to_owned(),
                title: tr("Approve").to_owned(),
                detail: Some(match pane {
                    Some(pane) => format!("{what} ({pane})"),
                    None => what,
                }),
            },
        ];
        self.open_overlay(PaletteKind::McpApproval, items, String::new(), window, cx);
    }

    /// The answer to the approval on screen.
    pub(crate) fn on_mcp_approval(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((request, reply)) = self.mcp.approvals.pop_front() {
            let answer = if id == "approve" {
                Approval::Approve(request.text)
            } else {
                Approval::Deny
            };
            let _ = reply.send(answer);
        }
        self.next_mcp_approval(window, cx);
    }
}
