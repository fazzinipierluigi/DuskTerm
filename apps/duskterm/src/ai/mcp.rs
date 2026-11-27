//! The mcp-server module in the app: a listener on the user's private unix socket while the
//! module is on, a thread per MCP client running the AI module's tools, and Tabby-style
//! approvals in the palette. Off, it has no thread and no socket.
//!
//! On Windows the listener is a named pipe that takes harness events only (`duskterm
//! harness-event`): MCP sessions (`duskterm mcp`) still need the Unix socket, so the serving
//! half is compiled but unused there.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use super::bridge::{self, HostRequest};
use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;
use dt_core::i18n::tr;
use dt_mod_ai::tools::{Approval, ApprovalRequest, Approver, ToolCall};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{Context, Window};
use std::collections::HashMap;
use std::collections::{HashSet, VecDeque};
use std::io::BufReader;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// The listening socket; dropping it stops the listener, disconnects every client and removes
/// the socket.
pub(crate) struct McpListener {
    #[cfg(unix)]
    path: PathBuf,
    /// The named pipe (Windows).
    #[cfg(windows)]
    pipe: String,
    stop: Arc<AtomicBool>,
    #[cfg(unix)]
    clients: Clients,
}

impl Drop for McpListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the blocking accept so the thread sees `stop`.
        #[cfg(unix)]
        {
            let _ = UnixStream::connect(&self.path);
            let _ = std::fs::remove_file(&self.path);
            // A client thread blocked reading its stream ends once the stream is shut down.
            self.clients.shut_down();
        }
        #[cfg(windows)]
        dt_mod_mcp_server::poke(&self.pipe);
    }
}

/// The connected clients' streams, so turning the module off disconnects them.
#[cfg(unix)]
#[derive(Clone, Default)]
struct Clients {
    streams: Arc<Mutex<HashMap<u64, UnixStream>>>,
    next: Arc<AtomicU64>,
}

/// Removes a client from [`Clients`] when its thread ends.
#[cfg(unix)]
struct Connected {
    clients: Clients,
    id: u64,
}

#[cfg(unix)]
impl Drop for Connected {
    fn drop(&mut self) {
        if let Ok(mut streams) = self.clients.streams.lock() {
            streams.remove(&self.id);
        }
    }
}

#[cfg(unix)]
impl Clients {
    /// Keeps a handle on `stream` while the returned guard lives; `None` if it cannot be shared.
    fn add(&self, stream: &UnixStream) -> Option<Connected> {
        let handle = stream.try_clone().ok()?;
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        self.streams.lock().ok()?.insert(id, handle);
        Some(Connected {
            clients: self.clone(),
            id,
        })
    }

    fn shut_down(&self) {
        if let Ok(mut streams) = self.streams.lock() {
            for (_, stream) in streams.drain() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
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

/// Binds the socket in a directory only this user can open. A symbolic link in its place is
/// refused, so the permissions are never set on another directory.
#[cfg(unix)]
fn bind(path: &PathBuf) -> std::io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        if !std::fs::symlink_metadata(dir)?.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the MCP socket directory is not a plain directory",
            ));
        }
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

/// Serves one MCP client until it disconnects or the module turns off (`stop`). A client whose
/// first line is a harness event (`duskterm harness-event`) gets nothing else: the event goes
/// to the UI thread and the stream closes.
#[cfg(unix)]
fn serve_client(stream: UnixStream, requests: &UnboundedSender<HostRequest>, stop: &AtomicBool) {
    use std::io::{BufRead as _, Read as _};
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader);
    let mut first = String::new();
    // An event line holds at most the payload twice over (JSON escapes) and a small envelope.
    let limit = u64::try_from(dt_mod_mcp_server::MAX_EVENT_LINE).unwrap_or(u64::MAX);
    if (&mut reader).take(limit).read_line(&mut first).is_err() {
        return;
    }
    #[cfg(feature = "harness")]
    if let Some(event) = dt_mod_mcp_server::harness_event(&first) {
        let _ = requests.unbounded_send(HostRequest::HarnessEvent {
            harness: event.harness,
            pane: event.pane,
            payload: event.payload,
        });
        return;
    }
    let reader = std::io::Cursor::new(first.into_bytes()).chain(reader);
    let audit = dt_config::data_dir().join("mcp-audit.log");
    let (mut runner, mut approver) = match bridge::mcp_runner(requests, &audit) {
        Ok(parts) => parts,
        Err(error) => {
            tracing::warn!(%error, "MCP client refused");
            return;
        }
    };
    let writer = stream;
    let mut shared: HashSet<String> = HashSet::new();
    let mut call = |name: &str, args: &dt_mod_mcp_server::Value| -> dt_mod_mcp_server::ToolAnswer {
        if stop.load(Ordering::SeqCst) {
            return ("The DuskTerm MCP server is off.".to_owned(), true);
        }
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
                display: dt_core::i18n::tr_with(
                    "Let the MCP client read pane {pane}",
                    &[("pane", &pane)],
                ),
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
    if let Err(error) = dt_mod_mcp_server::serve(BufReader::new(reader), writer, &mut call) {
        tracing::debug!(%error, "MCP client disconnected");
    }
}

/// Windows: reads one sender's harness event line and passes it to the UI thread. Anything
/// else is dropped, as MCP sessions do not come through the pipe.
#[cfg(windows)]
fn serve_event(stream: std::fs::File, requests: &UnboundedSender<HostRequest>) {
    use std::io::{BufRead as _, Read as _};
    let limit = u64::try_from(dt_mod_mcp_server::MAX_EVENT_LINE).unwrap_or(u64::MAX);
    let mut first = String::new();
    if BufReader::new(stream.take(limit))
        .read_line(&mut first)
        .is_err()
    {
        return;
    }
    #[cfg(feature = "harness")]
    if let Some(event) = dt_mod_mcp_server::harness_event(&first) {
        let _ = requests.unbounded_send(HostRequest::HarnessEvent {
            harness: event.harness,
            pane: event.pane,
            payload: event.payload,
        });
        return;
    }
    let _ = requests;
    tracing::debug!("the MCP pipe takes harness events only");
}

impl Workspace {
    /// Starts or stops the listener to follow the module; cheap when nothing changes.
    pub(crate) fn sync_mcp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.module_enabled(dt_mod_mcp_server::ID);
        if !wanted {
            if self.mcp.listener.take().is_some() || !self.mcp.approvals.is_empty() {
                // Dropped replies are denials; the clients are already disconnected.
                self.mcp.approvals.clear();
                self.mcp.asking = false;
                self.drop_overlays(PaletteKind::McpApproval, window, cx);
            }
            self.mcp.tried = false;
            return;
        }
        // Another window of this app may own the socket already.
        if std::mem::replace(&mut self.mcp.tried, true) {
            return;
        }
        self.listen_mcp(window, cx);
    }

    /// No listener on this system yet.
    #[cfg(not(any(unix, windows)))]
    #[allow(clippy::unused_self, reason = "same signature as the Unix listener")]
    fn listen_mcp(&mut self, _: &mut Window, _: &mut Context<Self>) {
        tracing::warn!("the MCP server is not available on this system yet");
    }

    /// Windows: the named pipe for harness events, each sender read on its own thread.
    #[cfg(windows)]
    fn listen_mcp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pipe = dt_mod_mcp_server::pipe_name();
        let mut listener = match dt_mod_mcp_server::PipeListener::bind(&pipe) {
            Ok(listener) => listener,
            Err(error) => {
                tracing::warn!(%error, %pipe, "MCP server cannot listen");
                return;
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (requests, incoming) = unbounded::<HostRequest>();
        let stopped = stop.clone();
        let spawned = std::thread::Builder::new()
            .name("mcp-server".to_owned())
            .spawn(move || {
                loop {
                    let stream = listener.accept();
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else {
                        // A sender that left at once; never a busy loop if the pipe fails.
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        continue;
                    };
                    let requests = requests.clone();
                    let _ = std::thread::Builder::new()
                        .name("mcp-client".to_owned())
                        .spawn(move || serve_event(stream, &requests));
                }
            });
        if spawned.is_err() {
            return;
        }
        self.mcp.listener = Some(McpListener { pipe, stop });
        self.serve_incoming(incoming, window, cx);
    }

    /// Binds the socket and serves each client on its own thread.
    #[cfg(unix)]
    fn listen_mcp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = dt_mod_mcp_server::socket_path() else {
            tracing::warn!(
                "MCP server cannot listen: {}",
                dt_mod_mcp_server::NO_RUNTIME_DIR
            );
            return;
        };
        let listener = match bind(&path) {
            Ok(listener) => listener,
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "MCP server cannot listen");
                return;
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let clients = Clients::default();
        let (requests, incoming) = unbounded::<HostRequest>();
        let (stopped, connected) = (stop.clone(), clients.clone());
        let spawned = std::thread::Builder::new()
            .name("mcp-server".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let Some(guard) = connected.add(&stream) else {
                        continue;
                    };
                    let (requests, stopped) = (requests.clone(), stopped.clone());
                    let _ = std::thread::Builder::new()
                        .name("mcp-client".to_owned())
                        .spawn(move || {
                            let _guard = guard;
                            serve_client(stream, &requests, &stopped);
                        });
                }
            });
        if spawned.is_err() {
            return;
        }
        self.mcp.listener = Some(McpListener {
            path,
            stop,
            clients,
        });
        self.serve_incoming(incoming, window, cx);
    }

    /// Passes the listener's requests to the UI thread until the listener goes away.
    #[cfg(any(unix, windows))]
    fn serve_incoming(
        &mut self,
        incoming: UnboundedReceiver<HostRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::Clients;
    use std::io::BufReader;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    #[test]
    fn turning_the_server_off_disconnects_its_clients() {
        let clients = Clients::default();
        let (app, client) = UnixStream::pair().unwrap();
        let guard = clients.add(&app).unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _guard = guard;
            let writer = app.try_clone().unwrap();
            let served = dt_mod_mcp_server::serve(BufReader::new(app), writer, &mut |_, _| {
                (String::new(), false)
            });
            let _ = done.send(served.is_ok());
        });
        clients.shut_down();
        assert_eq!(finished.recv_timeout(Duration::from_secs(5)), Ok(true));
        assert!(clients.streams.lock().unwrap().is_empty());
        drop(client);
    }

    #[test]
    fn a_linked_socket_directory_is_refused() {
        let base = std::env::temp_dir().join(format!("dt-mcp-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, base.join("duskterm")).unwrap();
        let refused = super::bind(&base.join("duskterm").join("mcp.sock"));
        assert!(refused.is_err());
        assert!(!elsewhere.join("mcp.sock").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_client_that_leaves_is_forgotten() {
        let clients = Clients::default();
        let (app, _client) = UnixStream::pair().unwrap();
        let guard = clients.add(&app).unwrap();
        assert_eq!(clients.streams.lock().unwrap().len(), 1);
        drop(guard);
        assert!(clients.streams.lock().unwrap().is_empty());
    }
}
