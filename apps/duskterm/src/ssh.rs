//! SSH profile flow: verify the server key, ask for credentials, open a pane.

use crate::palette::{PaletteItem, PaletteKind};
use crate::pane::{CancelCheck, Connector, PaneOptions, TerminalPane};
use crate::vault::ssh_password_key;
use crate::workspace::Workspace;
use dt_config::LoginScript;
use dt_config::config_dir;
use dt_core::profiles::Profile;
use dt_core::profiles::secret_key;
use dt_mod_ssh::SshError;
use dt_mod_ssh::{
    HostKey, HostKeyStatus, JumpHost, KnownHosts, SshAuth, SshConfig, SshSession, SshTarget,
    probe_host_key_via,
};
use dt_pty::{PtySink, TerminalBackend};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{Context, WeakEntity, Window};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};
use zeroize::Zeroizing;

const TRUST: &str = "trust";

/// SSH connections waiting for their turn. Each may ask for a key decision or a password,
/// so they run one at a time. A pane is set when the connection reuses an existing tab.
#[derive(Default)]
pub(crate) struct SshQueue {
    waiting: VecDeque<SshRequest>,
    /// The pane the current connection goes to, if it is not a new tab.
    target: Option<WeakEntity<TerminalPane>>,
    /// What the server already refused for the current connection.
    retry: Retry,
    /// The jump hosts of the current connection, while they are checked.
    pub(crate) jump: Option<crate::ssh_jump::JumpState>,
    /// The command the current connection runs instead of the login shell.
    remote_command: Option<String>,
    /// The command of the profile waiting for its username ("Ask every time").
    pub(crate) user_command: Option<String>,
    /// The tmux control client of the next queued connection, then of the current one.
    #[cfg(feature = "tmux")]
    pub(crate) next_control: Option<Arc<crate::tmux_control::Gateway>>,
    #[cfg(feature = "tmux")]
    control: Option<Arc<crate::tmux_control::Gateway>>,
}

struct SshRequest {
    profile: Profile,
    pane: Option<WeakEntity<TerminalPane>>,
    retry: Retry,
    /// The jump hosts a retry goes through again, so their passwords are not asked twice.
    jump: Option<crate::ssh_jump::JumpState>,
    /// [`crate::pane::PaneOptions::remote_command`] of the tab.
    remote_command: Option<String>,
    /// [`crate::pane::PaneOptions::tmux_gateway`] of a new tab.
    #[cfg(feature = "tmux")]
    control: Option<Arc<crate::tmux_control::Gateway>>,
}

/// What the server refused on an earlier try of the same connection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Retry {
    #[default]
    First,
    /// The SSH agent's keys: the saved password comes next, as Tabby's Auto.
    AgentRejected,
    /// The saved password: the user types one.
    PasswordRejected,
}

/// Where the credentials of one try come from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LoginPlan {
    /// The SSH agent; under Auto (`fallback`) a rejection goes on to the saved password.
    Agent { fallback: bool },
    /// A key file or the server's own prompts: no password is asked first.
    NoPassword,
    /// The saved password, or a prompt when there is none.
    Saved,
    /// A password prompt.
    Prompt,
}

/// Tabby's authentication methods. Auto tries the key file, then the running agent, then the
/// saved password, then asks.
fn login_plan(
    auth: Option<dt_config::SshAuth>,
    key_file: bool,
    agent: bool,
    retry: Retry,
) -> LoginPlan {
    use dt_config::SshAuth as Method;
    let password = if retry == Retry::PasswordRejected {
        LoginPlan::Prompt
    } else {
        LoginPlan::Saved
    };
    match auth {
        Some(Method::Agent) => LoginPlan::Agent { fallback: false },
        // Interactive asks the server's own prompts once connected.
        Some(Method::PublicKey | Method::KeyboardInteractive) => LoginPlan::NoPassword,
        None if key_file => LoginPlan::NoPassword,
        None if agent && retry == Retry::First => LoginPlan::Agent { fallback: true },
        Some(Method::Password) | None => password,
    }
}

/// Tabby's notice when the agent method finds no agent.
fn no_agent() -> &'static str {
    if cfg!(windows) {
        dt_core::i18n::tr("Agent auth selected, but no running Agent process is found")
    } else {
        dt_core::i18n::tr("Agent auth selected, but SSH_AUTH_SOCK is not set")
    }
}

/// The palette id of a trust answer: the key's algorithm, its base64 blob (empty when not
/// known; base64 has no colon), then its fingerprint.
pub(crate) fn trust_id(prefix: &str, key: &HostKey) -> String {
    format!(
        "{prefix}:{}:{}:{}",
        key.algorithm,
        key.public_key.as_deref().unwrap_or_default(),
        key.fingerprint
    )
}

/// The trust prompt: its rows and, when the server already has trusted keys of other
/// algorithms, a notice shown above them, as `OpenSSH` warns before it asks.
pub(crate) struct TrustPrompt {
    pub(crate) items: Vec<PaletteItem>,
    pub(crate) notice: Option<String>,
}

/// Builds the trust prompt. Cancel comes first, so a stray Enter never trusts a key.
pub(crate) fn trust_prompt(
    known: &KnownHosts,
    host: &str,
    port: u16,
    key: &HostKey,
    prefix: &str,
    trust_title: String,
) -> TrustPrompt {
    let items = vec![
        PaletteItem {
            id: String::new(),
            title: dt_core::i18n::tr("Cancel").to_owned(),
            detail: None,
        },
        PaletteItem {
            id: trust_id(prefix, key),
            title: trust_title,
            detail: Some(format!("{} {}", key.algorithm, key.fingerprint)),
        },
    ];
    let types = known.algorithms(host, port).join(", ");
    let notice = (!types.is_empty()).then(|| {
        dt_core::i18n::tr_with(
            "This server already has a trusted key of another type ({types}). A new key type can mean the server was reconfigured, or that someone is intercepting the connection.",
            &[("types", &types)],
        )
    });
    TrustPrompt { items, notice }
}

/// The refusal shown for a changed server key. When the old key comes from the user's
/// `~/.ssh/known_hosts`, which `DuskTerm` never edits, it says so and how to remove it there.
pub(crate) fn changed_notice(known: &KnownHosts, host: &str, port: u16, key: &HostKey) -> String {
    let refused = dt_core::i18n::tr_with(
        "The key of {host} CHANGED. Connection refused: {fingerprint}",
        &[("host", host), ("fingerprint", &key.fingerprint)],
    );
    if !known.conflict_in_user_file(host, port, key) {
        return refused;
    }
    let entry = if port == 22 {
        host.to_owned()
    } else {
        format!("'[{host}]:{port}'")
    };
    let hint = dt_core::i18n::tr_with(
        "The old key is in ~/.ssh/known_hosts, which DuskTerm does not edit. If the change is expected, remove it there with: ssh-keygen -R {entry}",
        &[("entry", &entry)],
    );
    format!("{refused}. {hint}")
}

impl Workspace {
    /// Opens the trust prompt with its notice, if any, above the rows.
    pub(crate) fn open_trust_prompt(
        &mut self,
        prompt: TrustPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_overlay(
            PaletteKind::SshTrust,
            prompt.items,
            String::new(),
            window,
            cx,
        );
        if let Some((palette, _)) = &self.overlay {
            palette.update(cx, |palette, cx| {
                palette.notice = prompt.notice;
                cx.notify();
            });
        }
    }
}

/// The key of a trust answer, from the id after its prefix and colon.
pub(crate) fn trusted_key(rest: &str) -> Option<HostKey> {
    let (algorithm, rest) = rest.split_once(':')?;
    let (public_key, fingerprint) = rest.split_once(':')?;
    (!algorithm.is_empty() && !fingerprint.is_empty()).then(|| HostKey {
        algorithm: algorithm.to_owned(),
        fingerprint: fingerprint.to_owned(),
        public_key: (!public_key.is_empty()).then(|| public_key.to_owned()),
    })
}

/// Where the password of a login comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PasswordSource {
    /// Typed by the user. Saved after a successful login when `remember` is set.
    Typed { remember: bool },
    /// Loaded from the keychain. Deleted when the server rejects it, as Tabby does.
    Saved,
    /// No password: the SSH agent's keys. Under Auto (`fallback`), a rejection asks for the
    /// password in the same tab.
    Agent { fallback: bool },
}

/// How one connection logs in.
#[derive(Clone, Debug)]
enum LoginMethod {
    KeyFile(String),
    /// The agent found when the pane opened; `None` is reported in the pane.
    Agent(Option<dt_mod_ssh::AgentSource>),
    Password,
    /// Tabby's "Interactive": every server prompt is asked.
    Interactive,
}

/// The running SSH session of a pane, for channels such as SFTP. Weak, so it never keeps a
/// closed connection alive.
pub(crate) type SshLink = Arc<Mutex<Option<Weak<SshSession>>>>;

/// Receives a saved password, or `None` when there is none or the vault stayed locked.
pub(crate) type PasswordDone = Box<
    dyn FnOnce(&mut Workspace, Option<Zeroizing<String>>, &mut Window, &mut Context<Workspace>),
>;

/// Wraps the output sink of a connection, as the auto sudo password module does.
pub(crate) type SinkWrap = Arc<dyn Fn(Arc<dyn PtySink>) -> Arc<dyn PtySink> + Send + Sync>;

/// Keychain entry of an SSH login: one per user, host and port.
/// The SSH target of the profile editor's password buttons.
pub(crate) fn editor_target(target: &crate::profile_editor::PasswordTarget) -> SshTarget {
    SshTarget {
        host: target.host.clone(),
        port: target.port,
        user: target.user.clone(),
    }
}

pub(crate) fn credential_url(target: &SshTarget) -> String {
    format!("ssh://{}@{}:{}", target.user, target.host, target.port)
}

/// Ties a key check to the request that started it, so a late answer cannot be applied to another host.
#[derive(Default)]
pub(crate) struct ProbeTracker {
    current: u64,
}

impl ProbeTracker {
    pub(crate) const fn start(&mut self) -> u64 {
        self.current += 1;
        self.current
    }

    pub(crate) const fn is_current(&self, ticket: u64) -> bool {
        self.current == ticket
    }

    pub(crate) const fn cancel(&mut self) {
        self.current += 1;
    }
}

pub(crate) fn known_hosts_path() -> std::path::PathBuf {
    config_dir().join("known_hosts")
}

/// The user's OpenSSH `~/.ssh/known_hosts`, read beside `DuskTerm`'s own file and never written.
/// `DUSKTERM_USER_KNOWN_HOSTS` names another file instead, and an empty value reads none, so
/// tests never read the developer's real file.
pub(crate) fn user_known_hosts_path() -> Option<std::path::PathBuf> {
    user_known_hosts_from(
        std::env::var_os("DUSKTERM_USER_KNOWN_HOSTS"),
        std::env::home_dir(),
    )
}

fn user_known_hosts_from(
    overridden: Option<std::ffi::OsString>,
    home: Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    match overridden {
        Some(path) if path.is_empty() => None,
        Some(path) => Some(path.into()),
        None => home.map(|home| home.join(".ssh").join("known_hosts")),
    }
}

/// The trusted keys: `DuskTerm`'s own file, which trusted keys are saved to, and the user's
/// OpenSSH file.
pub(crate) fn load_known_hosts() -> std::io::Result<KnownHosts> {
    KnownHosts::load_with_user(&known_hosts_path(), user_known_hosts_path().as_deref())
}

/// An SSH failure in the interface language. The text after a colon comes from the system or
/// the server and stays as it is.
pub(crate) fn error_text(error: &SshError) -> String {
    use dt_core::i18n::{tr, tr_with};
    match error {
        SshError::UnknownHostKey { fingerprint, .. } => tr_with(
            "The server key is not trusted yet: {detail}",
            &[("detail", fingerprint)],
        ),
        SshError::ChangedHostKey { expected, found } => tr_with(
            "The server key changed, expected {expected}, found {found}",
            &[("expected", expected), ("found", found)],
        ),
        SshError::RevokedHostKey { fingerprint } => tr_with(
            "The server key is revoked: {detail}",
            &[("detail", fingerprint)],
        ),
        SshError::AuthFailed => tr("Authentication failed").to_owned(),
        SshError::BadKey => tr("The private key could not be read").to_owned(),
        SshError::Cancelled => tr("The connection was cancelled").to_owned(),
        SshError::Timeout => tr("Connection timed out").to_owned(),
        SshError::Connect(detail) => tr_with("Connection failed: {error}", &[("error", detail)]),
        SshError::Agent(detail) => tr_with(
            "The SSH agent is not available: {detail}",
            &[("detail", detail)],
        ),
    }
}

/// The known hosts file could not be read. The system's message stays as it is.
pub(crate) fn known_hosts_error_text(error: &std::io::Error) -> String {
    dt_core::i18n::tr_with(
        "Could not read the known hosts file: {detail}",
        &[("detail", &error.to_string())],
    )
}

/// A host key could not be stored.
pub(crate) fn trust_error_text(error: &dt_config::ConfigError) -> String {
    use dt_config::ConfigError;
    use dt_core::i18n::{tr, tr_with};
    match error {
        ConfigError::ReadOnly(detail)
            if detail == "this server already has a different trusted key" =>
        {
            tr("This server already has a different trusted key").to_owned()
        }
        ConfigError::ReadOnly(detail) if detail == "this server key is revoked" => {
            tr("This server key is revoked").to_owned()
        }
        ConfigError::ReadOnly(detail)
            if detail == "the server key does not match its fingerprint" =>
        {
            tr("The server key does not match its fingerprint").to_owned()
        }
        ConfigError::Io(error) => tr_with(
            "Could not save the known hosts file: {detail}",
            &[("detail", &error.to_string())],
        ),
        other => tr_with(
            "Could not save the known hosts file: {detail}",
            &[("detail", &other.to_string())],
        ),
    }
}

/// Rewrites a known key the own file holds only as a fingerprint, such as a Tabby import, as a
/// full OpenSSH line. A failure leaves the old line, which still matches, so it is only logged.
pub(crate) fn upgrade_known_key(mut known: KnownHosts, host: &str, port: u16, key: &HostKey) {
    if let Err(error) = known.trust_key(host, port, key) {
        tracing::warn!(%error, "known host key not rewritten in the OpenSSH format");
    }
}

pub(crate) fn notice(
    workspace: &mut Workspace,
    message: String,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_NOTICE") {
        // Real-key flows read the notice here, as the pane's text is read from a file.
        let _ = std::fs::write(path, &message);
    }
    workspace.pending_ssh = None;
    workspace.ssh_queue.jump = None;
    workspace.ssh_queue.remote_command = None;
    // A restored or reconnecting tab shows the reason itself, as Tabby does.
    if let Some(pane) = workspace
        .ssh_queue
        .target
        .take()
        .and_then(|pane| pane.upgrade())
    {
        pane.update(cx, |pane, _| pane.end_connection(&message));
        workspace.next_ssh(window, cx);
        return;
    }
    let items = vec![PaletteItem {
        id: String::new(),
        title: message,
        detail: None,
    }];
    workspace.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
}

#[allow(
    clippy::too_many_arguments,
    reason = "one connection's settings, captured once"
)]
fn connector(
    target: SshTarget,
    forwards: Vec<dt_mod_ssh::LocalForward>,
    password: Option<Zeroizing<String>>,
    method: LoginMethod,
    outcome: Option<UnboundedSender<bool>>,
    wrap: Option<SinkWrap>,
    scripts: Vec<LoginScript>,
    link: SshLink,
    verify_host_keys: bool,
    // The SSH settings that find the agent, when the profile forwards it.
    agent_forward: Option<dt_config::SshSettings>,
    x11: bool,
    jump: Option<JumpHost>,
    prompter: dt_mod_ssh::Prompter,
    command: Option<String>,
) -> Connector {
    Arc::new(
        move |cols, rows, sink: Arc<dyn PtySink>, cancelled: CancelCheck| {
            // Each connection runs the login scripts from the start, as Tabby.
            let (sink, scripts) = crate::login_tee::wrap(&scripts, sink);
            let sink = match &wrap {
                Some(wrap) => wrap(sink),
                None => sink,
            };
            let auth = match &method {
                LoginMethod::KeyFile(file) => {
                    let pem = std::fs::read_to_string(file).map_err(|_| {
                        dt_core::i18n::tr("The private key file cannot be read").to_owned()
                    })?;
                    SshAuth::Key {
                        pem: Zeroizing::new(pem),
                        passphrase: None,
                    }
                }
                LoginMethod::Agent(Some(source)) => SshAuth::Agent {
                    source: source.clone(),
                },
                LoginMethod::Agent(None) => return Err(no_agent().to_owned()),
                LoginMethod::Password => SshAuth::Password(password.clone().unwrap_or_default()),
                LoginMethod::Interactive => SshAuth::Interactive,
            };
            // The store is read again here, so a key changed since the first check is still refused.
            let known = if verify_host_keys {
                load_known_hosts().map_err(|error| known_hosts_error_text(&error))?
            } else {
                KnownHosts::accept_any()
            };
            let config = SshConfig {
                target: target.clone(),
                auth,
                cols,
                rows,
                forwards: forwards.clone(),
                // Tabby's agent forwarding reaches the agent running now, if any.
                agent_forward: agent_forward.as_ref().and_then(dt_mod_ssh::agent_source),
                jump: jump.clone().map(Box::new),
                prompter: Some(prompter.clone()),
                command: command.clone(),
                // A fresh fake cookie each connection; no display means no X11, as OpenSSH.
                x11: if x11 {
                    dt_mod_ssh::X11Display::local()
                } else {
                    None
                },
            };
            let report = |accepted: bool| {
                if let Some(outcome) = &outcome {
                    let _ = outcome.unbounded_send(accepted);
                }
            };
            match SshSession::connect_cancellable(config, &known, sink, cancelled) {
                Ok(session) => {
                    report(true);
                    let session = Arc::new(session);
                    if let Ok(mut slot) = link.lock() {
                        *slot = Some(Arc::downgrade(&session));
                    }
                    let session = session as Arc<dyn TerminalBackend>;
                    if let Some(state) = &scripts {
                        crate::login_tee::attach(state, &session);
                    }
                    Ok(session)
                }
                Err(error) => {
                    if matches!(error, SshError::AuthFailed) {
                        report(false);
                    }
                    Err(error_text(&error))
                }
            }
        },
    )
}

impl Workspace {
    /// The SSH profile of the focused tab, while its connection is open: the host that tmux and
    /// container lists also look at.
    #[cfg(any(feature = "tmux", feature = "docker"))]
    pub(crate) fn focused_host(&self, cx: &gpui::App) -> Option<(Profile, Arc<SshSession>)> {
        let pane = self.active_pane()?;
        let pane = pane.read(cx);
        let session = pane.ssh_session()?;
        let id = pane.profile_id()?;
        let profile = self
            .profiles()
            .into_iter()
            .find(|profile| profile.id == id && profile.ssh.is_some())?;
        Some((profile, session))
    }

    /// Opens an SSH profile in a new tab once earlier connections are settled.
    pub(crate) fn begin_ssh(
        &mut self,
        profile: Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_ssh_command(profile, None, window, cx);
    }

    /// Opens an SSH profile in a new tab that runs `command` instead of the login shell.
    pub(crate) fn begin_ssh_command(
        &mut self,
        profile: Profile,
        command: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An empty username is Tabby's "Ask every time".
        if profile
            .ssh
            .as_ref()
            .is_some_and(|ssh| ssh.user.trim().is_empty())
        {
            self.user_for = Some(profile);
            self.ssh_queue.user_command = command;
            self.open_overlay(PaletteKind::SshUser, Vec::new(), String::new(), window, cx);
            return;
        }
        self.queue_ssh_command(profile, None, command, window, cx);
    }

    /// Opens an SSH profile in a new tab that runs `command`, a `tmux -CC` read by `gateway`.
    #[cfg(feature = "tmux")]
    pub(crate) fn begin_ssh_control(
        &mut self,
        profile: Profile,
        command: String,
        gateway: Arc<crate::tmux_control::Gateway>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ssh_queue.next_control = Some(gateway);
        self.begin_ssh_command(profile, Some(command), window, cx);
    }

    /// The username typed for an "Ask every time" profile.
    pub(crate) fn on_ssh_user(&mut self, user: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut profile) = self.user_for.take() else {
            return;
        };
        let command = self.ssh_queue.user_command.take();
        if user.trim().is_empty() {
            return;
        }
        if let Some(ssh) = profile.ssh.as_mut() {
            user.trim().clone_into(&mut ssh.user);
        }
        self.queue_ssh_command(profile, None, command, window, cx);
    }

    /// Queues a connection, into `pane` when it reuses a restored or closed tab.
    pub(crate) fn queue_ssh(
        &mut self,
        profile: Profile,
        pane: Option<WeakEntity<TerminalPane>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.queue_ssh_command(profile, pane, None, window, cx);
    }

    /// Queues a connection that runs `command` instead of the login shell.
    fn queue_ssh_command(
        &mut self,
        profile: Profile,
        pane: Option<WeakEntity<TerminalPane>>,
        command: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ssh_queue.waiting.push_back(SshRequest {
            profile,
            pane,
            retry: Retry::First,
            jump: None,
            remote_command: command,
            #[cfg(feature = "tmux")]
            control: self.ssh_queue.next_control.take(),
        });
        if self.pending_ssh.is_none() {
            self.next_ssh(window, cx);
        }
    }

    /// Starts the next queued connection whose pane still exists.
    pub(crate) fn next_ssh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(request) = self.ssh_queue.waiting.pop_front() {
            if request
                .pane
                .as_ref()
                .is_some_and(|pane| pane.upgrade().is_none())
            {
                continue;
            }
            self.ssh_queue.target = request.pane;
            self.ssh_queue.retry = request.retry;
            self.ssh_queue.jump = request.jump;
            self.ssh_queue.remote_command = request.remote_command;
            #[cfg(feature = "tmux")]
            {
                self.ssh_queue.control = request.control;
            }
            self.check_host_key(request.profile, window, cx);
            return;
        }
    }

    /// Ends the current connection attempt without connecting, then starts the next one.
    pub(crate) fn cancel_ssh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_ssh = None;
        self.ssh_queue.jump = None;
        self.ssh_queue.remote_command = None;
        #[cfg(feature = "tmux")]
        {
            self.ssh_queue.control = None;
        }
        self.ssh_probes.cancel();
        if let Some(pane) = self.ssh_queue.target.take().and_then(|pane| pane.upgrade()) {
            pane.update(cx, |pane, _| {
                pane.end_connection(dt_core::i18n::tr("Connection cancelled."));
            });
        }
        self.next_ssh(window, cx);
    }

    /// Checks the server key, without sending credentials.
    pub(crate) fn check_host_key(
        &mut self,
        profile: Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ssh) = profile.ssh.clone() else {
            return self.next_ssh(window, cx);
        };
        let id = profile.id.clone();
        self.pending_ssh = Some(profile);
        // Tabby's jump hosts are checked first; this runs again once they are ready.
        if self.start_jump_chain(&id, window, cx) {
            return;
        }
        let through = match self.jump_host() {
            Ok(through) => through,
            Err(error) => return notice(self, format!("SSH: {error}"), window, cx),
        };
        let prefer = self.trusted_keys();
        let ticket = self.ssh_probes.start();
        cx.spawn_in(window, async move |this, cx| {
            let (host, port) = (ssh.host.clone(), ssh.port);
            let probed = cx
                .background_executor()
                .spawn(async move { probe_host_key_via(through.as_ref(), &prefer, &host, port) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.ssh_probes.is_current(ticket) {
                    return;
                }
                match probed {
                    Ok(key) => this.on_ssh_fingerprint(&key, window, cx),
                    // A jump host that refused the agent's keys or a saved password asks again.
                    Err(SshError::AuthFailed) if this.retry_jump_login(window, cx) => {}
                    Err(error) => {
                        notice(this, format!("SSH: {}", error_text(&error)), window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The trusted keys, read so a probe asks for their algorithms first. Empty when host keys
    /// are not checked or the store cannot be read; the check after the probe reports that.
    pub(crate) fn trusted_keys(&self) -> KnownHosts {
        if self.config.ssh.verify_host_keys {
            load_known_hosts().unwrap_or_default()
        } else {
            KnownHosts::in_memory()
        }
    }

    fn on_ssh_fingerprint(&mut self, key: &HostKey, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ssh) = self
            .pending_ssh
            .as_ref()
            .and_then(|profile| profile.ssh.clone())
        else {
            return;
        };
        // Tabby's "Verify host keys" turned off: connect without asking.
        if !self.config.ssh.verify_host_keys {
            return self.ask_ssh_credentials(window, cx);
        }
        let known = match load_known_hosts() {
            Ok(known) => known,
            Err(error) => return notice(self, format!("SSH: {error}"), window, cx),
        };
        match known.status_of(&ssh.host, ssh.port, key) {
            HostKeyStatus::Known => {
                upgrade_known_key(known, &ssh.host, ssh.port, key);
                self.ask_ssh_credentials(window, cx);
            }
            HostKeyStatus::Changed => notice(
                self,
                changed_notice(&known, &ssh.host, ssh.port, key),
                window,
                cx,
            ),
            // Never offered for trust, like a changed key.
            HostKeyStatus::Revoked => notice(
                self,
                dt_core::i18n::tr_with(
                    "The key of {host} is REVOKED. Connection refused: {fingerprint}",
                    &[("host", &ssh.host), ("fingerprint", &key.fingerprint)],
                ),
                window,
                cx,
            ),
            HostKeyStatus::Unknown => {
                let prompt = trust_prompt(
                    &known,
                    &ssh.host,
                    ssh.port,
                    key,
                    TRUST,
                    dt_core::i18n::tr_with(
                        "Trust {host}:{port}",
                        &[("host", &ssh.host), ("port", &ssh.port.to_string())],
                    ),
                );
                self.open_trust_prompt(prompt, window, cx);
            }
        }
    }

    pub(crate) fn on_ssh_trust(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = id
            .strip_prefix(crate::ssh_jump::JUMP_TRUST)
            .and_then(|rest| rest.strip_prefix(':'))
            .and_then(trusted_key)
        {
            return self.on_jump_trust(&key, window, cx);
        }
        let Some(key) = id
            .strip_prefix(TRUST)
            .and_then(|rest| rest.strip_prefix(':'))
            .and_then(trusted_key)
        else {
            return self.cancel_ssh(window, cx);
        };
        let Some(ssh) = self
            .pending_ssh
            .as_ref()
            .and_then(|profile| profile.ssh.clone())
        else {
            return;
        };
        let trusted = load_known_hosts()
            .map_err(|error| known_hosts_error_text(&error))
            .and_then(|mut known| {
                known
                    .trust_key(&ssh.host, ssh.port, &key)
                    .map_err(|error| trust_error_text(&error))
            });
        match trusted {
            Ok(()) => self.ask_ssh_credentials(window, cx),
            Err(error) => notice(self, format!("SSH: {error}"), window, cx),
        }
    }

    fn ask_ssh_credentials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ssh) = self.pending_ssh.as_ref().and_then(|p| p.ssh.as_ref()) else {
            return;
        };
        let plan = login_plan(
            ssh.auth,
            !ssh.private_keys.is_empty(),
            dt_mod_ssh::agent_source(&self.config.ssh).is_some(),
            std::mem::take(&mut self.ssh_queue.retry),
        );
        let target = match plan {
            LoginPlan::Agent { fallback } => {
                return self.open_ssh_pane(None, PasswordSource::Agent { fallback }, window, cx);
            }
            LoginPlan::NoPassword => {
                return self.open_ssh_pane(
                    None,
                    PasswordSource::Typed { remember: false },
                    window,
                    cx,
                );
            }
            LoginPlan::Prompt => {
                return self.open_overlay(
                    PaletteKind::Password,
                    Vec::new(),
                    String::new(),
                    window,
                    cx,
                );
            }
            LoginPlan::Saved => match self.pending_ssh.as_ref().and_then(pending_target) {
                Some(target) => target,
                None => return,
            },
        };
        // A saved password logs in without a prompt, as Tabby does.
        let ticket = self.ssh_probes.start();
        self.load_password(
            target,
            window,
            cx,
            Box::new(move |this, saved, window, cx| {
                if !this.ssh_probes.is_current(ticket) {
                    return;
                }
                match saved {
                    Some(password) => {
                        this.open_ssh_pane(Some(password), PasswordSource::Saved, window, cx);
                    }
                    None => this.open_overlay(
                        PaletteKind::Password,
                        Vec::new(),
                        String::new(),
                        window,
                        cx,
                    ),
                }
            }),
        );
    }

    /// Reads a saved SSH password: from the vault when one is set up, as Tabby, else from the
    /// system keychain. A locked vault asks for its passphrase first.
    pub(crate) fn load_password(
        &mut self,
        target: SshTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: PasswordDone,
    ) {
        if self.vault.exists() {
            let key = ssh_password_key(&target.user, &target.host, target.port);
            return self.with_vault(
                Box::new(move |this, open, window, cx| {
                    let saved = this
                        .vault
                        .unlocked
                        .as_ref()
                        .filter(|_| open)
                        .and_then(|vault| vault.get(&key))
                        .map(|value| Zeroizing::new(value.to_owned()));
                    done(this, saved, window, cx);
                }),
                window,
                cx,
            );
        }
        let read = cx.read_credentials(&credential_url(&target));
        cx.spawn_in(window, async move |this, cx| {
            let saved = read.await.ok().flatten().and_then(|(user, secret)| {
                (user == target.user)
                    .then(|| String::from_utf8(secret).ok())
                    .flatten()
                    .map(Zeroizing::new)
            });
            let _ = this.update_in(cx, |this, window, cx| done(this, saved, window, cx));
        })
        .detach();
    }

    fn save_password(
        &mut self,
        target: &SshTarget,
        password: Zeroizing<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vault.exists() {
            let key = ssh_password_key(&target.user, &target.host, target.port);
            return self.with_vault(
                Box::new(move |this, open, window, cx| {
                    if open {
                        this.vault_update(window, cx, |vault| vault.set(&key, &password));
                    }
                }),
                window,
                cx,
            );
        }
        let write =
            cx.write_credentials(&credential_url(target), &target.user, password.as_bytes());
        cx.spawn(async move |_, _| {
            if let Err(error) = write.await {
                tracing::warn!(%error, "could not save the SSH password in the keychain");
            }
        })
        .detach();
    }

    /// Saves a password from the profile editor's Set password.
    pub(crate) fn remember_password(
        &mut self,
        target: &SshTarget,
        password: Zeroizing<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_password(target, password, window, cx);
    }

    /// Removes a saved password, as the profile editor's Forget.
    pub(crate) fn forget_password(
        &mut self,
        target: &SshTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_password(target, window, cx);
    }

    fn delete_password(&mut self, target: &SshTarget, window: &mut Window, cx: &mut Context<Self>) {
        if self.vault.exists() {
            let key = ssh_password_key(&target.user, &target.host, target.port);
            return self.with_vault(
                Box::new(move |this, open, window, cx| {
                    if open {
                        this.vault_update(window, cx, |vault| {
                            vault.remove(&key);
                        });
                    }
                }),
                window,
                cx,
            );
        }
        let delete = cx.delete_credentials(&credential_url(target));
        cx.spawn(async move |_, _| {
            let _ = delete.await;
        })
        .detach();
    }

    pub(crate) fn on_ssh_password(
        &mut self,
        password: &str,
        remember: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_ssh_pane(
            Some(Zeroizing::new(password.to_owned())),
            PasswordSource::Typed { remember },
            window,
            cx,
        );
    }

    fn open_ssh_pane(
        &mut self,
        password: Option<Zeroizing<String>>,
        source: PasswordSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.pending_ssh.take() else {
            return;
        };
        let into = self.ssh_queue.target.take();
        let scripts = profile
            .ssh
            .as_ref()
            .map_or_else(Vec::new, |ssh| ssh.login_scripts.clone());
        let keys: Vec<String> = scripts
            .iter()
            .filter_map(|script| secret_key(&script.send).map(str::to_owned))
            .collect();
        // Login script answers kept in the secret store are read before connecting.
        self.resolve_secrets(
            keys,
            window,
            cx,
            Box::new(move |this, secrets, window, cx| {
                let scripts = scripts
                    .into_iter()
                    .map(|mut script| {
                        if let Some(key) = secret_key(&script.send) {
                            script.send = secrets
                                .get(key)
                                .map_or_else(String::new, |value| value.to_string());
                        }
                        script
                    })
                    .collect();
                this.finish_ssh_pane(profile, into, password, source, scripts, window, cx);
            }),
        );
    }

    #[allow(clippy::too_many_arguments, reason = "one login attempt")]
    fn finish_ssh_pane(
        &mut self,
        profile: Profile,
        into: Option<WeakEntity<TerminalPane>>,
        password: Option<Zeroizing<String>>,
        source: PasswordSource,
        scripts: Vec<LoginScript>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(target), Some(key_file)) = (
            pending_target(&profile),
            profile.ssh.as_ref().map(|ssh| {
                if ssh.auth == Some(dt_config::SshAuth::Password) {
                    None
                } else {
                    ssh.private_keys.first().cloned()
                }
            }),
        ) else {
            return;
        };
        let method = match (source, key_file) {
            // A missing agent still goes to the agent, so the pane reports it.
            (PasswordSource::Agent { .. }, _) => {
                LoginMethod::Agent(dt_mod_ssh::agent_source(&self.config.ssh))
            }
            _ if profile.ssh.as_ref().and_then(|ssh| ssh.auth)
                == Some(dt_config::SshAuth::KeyboardInteractive) =>
            {
                LoginMethod::Interactive
            }
            (_, Some(file)) => LoginMethod::KeyFile(file),
            (_, None) => LoginMethod::Password,
        };
        let watched = (password.is_some() && source != PasswordSource::Typed { remember: false })
            || source == PasswordSource::Agent { fallback: true };
        let (outcome, outcomes) = unbounded();
        let link: SshLink = Arc::default();
        #[cfg(feature = "auto-sudo")]
        let (sudo, wrap) = if self.module_enabled(dt_mod_auto_sudo::ID) {
            let (watch, wrap) = crate::sudo::watch(target.clone());
            (Some(watch), Some(wrap))
        } else {
            (None, None)
        };
        #[cfg(not(feature = "auto-sudo"))]
        let wrap: Option<SinkWrap> = None;
        let forwards = forwards_of(&profile);
        let forwards_agent = profile.ssh.as_ref().is_some_and(|ssh| ssh.agent_forward);
        let jump = match self.jump_host() {
            Ok(jump) => jump,
            Err(error) => {
                self.ssh_queue.target = into;
                return notice(self, format!("SSH: {error}"), window, cx);
            }
        };
        let connector = connector(
            target.clone(),
            forwards,
            password.clone(),
            method,
            watched.then_some(outcome),
            wrap,
            scripts,
            link.clone(),
            self.config.ssh.verify_host_keys,
            forwards_agent.then(|| self.config.ssh.clone()),
            profile.ssh.as_ref().is_some_and(|ssh| ssh.x11),
            jump,
            self.ssh_prompter(window, cx),
            self.ssh_queue.remote_command.clone(),
        );
        // The jump hosts' credentials now live only in this pane's connector, and in a retry
        // after a refused guess.
        let jump = self.ssh_queue.jump.take().filter(|_| watched);
        let pane = if let Some(pane) = into.and_then(|pane| pane.upgrade()) {
            pane.update(cx, |pane, cx| pane.connect(connector, cx));
            Some(pane)
        } else {
            let command = self.ssh_queue.remote_command.clone();
            #[allow(unused_mut)]
            let mut options = pane_options(&profile, connector, command);
            #[cfg(feature = "tmux")]
            {
                options.tmux_gateway = self.ssh_queue.control.take();
            }
            self.open_tab(options, window, cx);
            self.active_pane()
        };
        if let Some(pane) = &pane {
            pane.update(cx, |pane, _| pane.ssh_link = Some(link));
        }
        #[cfg(feature = "auto-sudo")]
        if let (Some(watch), Some(pane)) = (sudo, &pane) {
            pane.update(cx, |pane, cx| pane.watch_sudo(watch, cx));
        }
        if let (true, Some(pane)) = (watched, pane) {
            Self::watch_login(
                profile,
                target,
                password.unwrap_or_default(),
                source,
                pane.downgrade(),
                jump,
                outcomes,
                window,
                cx,
            );
        }
        self.next_ssh(window, cx);
    }

    /// Saves a remembered password once the server accepts it, or deletes a saved one it rejects
    /// and asks again in the same tab.
    #[allow(clippy::too_many_arguments, reason = "one login attempt")]
    fn watch_login(
        profile: Profile,
        target: SshTarget,
        password: Zeroizing<String>,
        source: PasswordSource,
        pane: WeakEntity<TerminalPane>,
        jump: Option<crate::ssh_jump::JumpState>,
        mut outcomes: futures::channel::mpsc::UnboundedReceiver<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let Some(accepted) = outcomes.next().await else {
                return;
            };
            match (accepted, source) {
                (true, PasswordSource::Typed { remember: true }) => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.save_password(&target, password, window, cx);
                    });
                }
                (false, PasswordSource::Saved | PasswordSource::Agent { fallback: true }) => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        let (line, retry) = if source == PasswordSource::Saved {
                            this.delete_password(&target, window, cx);
                            (
                                dt_core::i18n::tr(
                                    "The saved password was rejected. Asking again...",
                                ),
                                Retry::PasswordRejected,
                            )
                        } else {
                            (
                                dt_core::i18n::tr(
                                    "The SSH agent's keys were rejected. Trying the password...",
                                ),
                                Retry::AgentRejected,
                            )
                        };
                        let remote_command = pane.upgrade().and_then(|pane| {
                            pane.update(cx, |pane, _| {
                                pane.show_line(line);
                                pane.remote_command().map(str::to_owned)
                            })
                        });
                        this.ssh_queue.waiting.push_back(SshRequest {
                            profile,
                            pane: Some(pane),
                            retry,
                            jump,
                            remote_command,
                            #[cfg(feature = "tmux")]
                            control: None,
                        });
                        if this.pending_ssh.is_none() {
                            this.next_ssh(window, cx);
                        }
                    });
                }
                _ => {}
            }
        })
        .detach();
    }

    /// Reconnects a closed SSH pane with its profile, as Tabby does on a key press.
    pub(crate) fn reconnect_ssh(
        &mut self,
        pane: &gpui::Entity<TerminalPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = pane.read(cx).profile_id().map(str::to_owned) else {
            return;
        };
        let Some(profile) = self
            .profiles()
            .into_iter()
            .find(|profile| profile.id == id && profile.ssh.is_some())
        else {
            return;
        };
        let target = pane.downgrade();
        let queued = self.ssh_queue.target.as_ref() == Some(&target)
            || self
                .ssh_queue
                .waiting
                .iter()
                .any(|request| request.pane.as_ref() == Some(&target));
        if !queued {
            pane.update(cx, |pane, _| {
                pane.show_line(dt_core::i18n::tr("Reconnecting..."));
            });
            // A tmux tab attaches again, instead of opening the login shell.
            let command = pane.read(cx).remote_command().map(str::to_owned);
            self.queue_ssh_command(profile, Some(target), command, window, cx);
        }
    }
}

/// A new SSH tab of `profile`, running `remote_command` instead of the login shell if set.
fn pane_options(
    profile: &Profile,
    connector: Connector,
    remote_command: Option<String>,
) -> PaneOptions {
    PaneOptions {
        connector: Some(connector),
        profile_id: Some(profile.id.clone()),
        title: Some(profile.name.clone()),
        fixed_title: profile.disable_dynamic_title,
        clear_on_connect: profile.clear_on_connect,
        reconnectable: true,
        connection: crate::connection_bar::connection(profile),
        remote_command,
        ..PaneOptions::default()
    }
}

/// Tabby's forwarded ports (Local, Remote, Dynamic), opened with the session.
fn forwards_of(profile: &Profile) -> Vec<dt_mod_ssh::LocalForward> {
    profile.ssh.as_ref().map_or_else(Vec::new, |ssh| {
        ssh.forwarded_ports
            .iter()
            .map(|port| dt_mod_ssh::LocalForward {
                bind_host: if port.host.is_empty() {
                    "127.0.0.1".to_owned()
                } else {
                    port.host.clone()
                },
                bind_port: port.port,
                target_host: port.target_address.clone(),
                target_port: port.target_port,
                dynamic: port.kind == dt_config::ForwardKind::Dynamic,
                remote: port.kind == dt_config::ForwardKind::Remote,
            })
            .collect()
    })
}

pub(crate) fn pending_target(profile: &Profile) -> Option<SshTarget> {
    profile.ssh.as_ref().map(|ssh| SshTarget {
        host: ssh.host.clone(),
        port: ssh.port,
        user: ssh.user.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        HostKey, LoginPlan, ProbeTracker, Retry, SshTarget, changed_notice, credential_url,
        login_plan, trust_id, trust_prompt, trusted_key, user_known_hosts_from,
    };
    use dt_config::SshAuth as Method;
    use dt_mod_ssh::KnownHosts;

    fn key(algorithm: &str, fingerprint: &str) -> HostKey {
        HostKey {
            algorithm: algorithm.to_owned(),
            fingerprint: fingerprint.to_owned(),
            public_key: None,
        }
    }

    /// A directory removed when dropped, even when the test fails.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> std::io::Result<Self> {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("dt-{tag}-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir)?;
            Ok(Self(dir))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn unknown_key_with_other_types_shows_notice() -> Result<(), Box<dyn std::error::Error>> {
        let dir = Scratch::new("notice")?;
        let mut known = KnownHosts::load_with_user(&dir.0.join("known_hosts"), None)?;
        known.trust_key("host", 22, &key("ssh-ed25519", "SHA256:ed"))?;
        let offered = key("ecdsa-sha2-nistp256", "SHA256:ec");
        let prompt = trust_prompt(
            &known,
            "host",
            22,
            &offered,
            "trust",
            "Trust host:22".to_owned(),
        );
        // The notice is a header, not a row: Cancel and Trust only, Cancel first (the default).
        assert_eq!(prompt.items.len(), 2);
        assert_eq!(prompt.items[0].id, "");
        assert_eq!(prompt.items[0].title, "Cancel");
        assert!(prompt.items[1].id.starts_with("trust:"));
        let notice = prompt.notice.as_deref().unwrap_or_default();
        assert!(notice.contains("(ssh-ed25519)"), "{notice}");
        assert!(notice.contains("intercepting"), "{notice}");
        // A host with no keys gets no notice.
        let none = trust_prompt(
            &KnownHosts::in_memory(),
            "new",
            22,
            &offered,
            "trust",
            "Trust".to_owned(),
        );
        assert_eq!(none.items.len(), 2);
        assert!(none.notice.is_none());
        Ok(())
    }

    #[test]
    fn auto_tries_the_agent_then_the_saved_password_then_asks() {
        assert_eq!(
            login_plan(None, false, true, Retry::First),
            LoginPlan::Agent { fallback: true }
        );
        // The agent's keys were refused: the saved password is used, not a prompt.
        assert_eq!(
            login_plan(None, false, true, Retry::AgentRejected),
            LoginPlan::Saved
        );
        assert_eq!(
            login_plan(None, false, true, Retry::PasswordRejected),
            LoginPlan::Prompt
        );
        assert_eq!(
            login_plan(None, false, false, Retry::First),
            LoginPlan::Saved
        );
        assert_eq!(
            login_plan(None, true, true, Retry::First),
            LoginPlan::NoPassword
        );
    }

    #[test]
    fn chosen_methods_are_kept() {
        assert_eq!(
            login_plan(Some(Method::Agent), true, false, Retry::First),
            LoginPlan::Agent { fallback: false }
        );
        assert_eq!(
            login_plan(Some(Method::Password), true, true, Retry::First),
            LoginPlan::Saved
        );
        assert_eq!(
            login_plan(Some(Method::Password), false, true, Retry::PasswordRejected),
            LoginPlan::Prompt
        );
        assert_eq!(
            login_plan(Some(Method::KeyboardInteractive), false, true, Retry::First),
            LoginPlan::NoPassword
        );
    }

    #[test]
    fn user_known_hosts_can_be_moved_or_turned_off() {
        use std::path::PathBuf;
        let home = Some(PathBuf::from("/home/dusk"));
        assert_eq!(
            user_known_hosts_from(None, home.clone()),
            Some(PathBuf::from("/home/dusk/.ssh/known_hosts"))
        );
        assert_eq!(user_known_hosts_from(Some("".into()), home.clone()), None);
        assert_eq!(
            user_known_hosts_from(Some("/tmp/kh".into()), home),
            Some(PathBuf::from("/tmp/kh"))
        );
        assert_eq!(user_known_hosts_from(None, None), None);
    }

    #[test]
    fn trust_answers_carry_the_key_algorithm() {
        let key = HostKey {
            algorithm: "ecdsa-sha2-nistp256".to_owned(),
            fingerprint: "SHA256:abc:def".to_owned(),
            public_key: Some("AAAAE2VjZHNh+/=".to_owned()),
        };
        let id = trust_id("trust", &key);
        assert_eq!(id.strip_prefix("trust:").and_then(trusted_key), Some(key));
        let imported = HostKey {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: "SHA256:ed".to_owned(),
            public_key: None,
        };
        let id = trust_id("trust", &imported);
        assert_eq!(
            id.strip_prefix("trust:").and_then(trusted_key),
            Some(imported)
        );
        assert_eq!(trusted_key("SHA256only"), None);
    }

    #[test]
    fn credentials_are_kept_per_user_host_and_port() {
        let target = SshTarget {
            host: "example.org".to_owned(),
            port: 2222,
            user: "dusk".to_owned(),
        };
        assert_eq!(credential_url(&target), "ssh://dusk@example.org:2222");
    }

    #[test]
    fn only_the_latest_probe_is_accepted() {
        let mut probes = ProbeTracker::default();
        let first = probes.start();
        let second = probes.start();
        assert!(!probes.is_current(first));
        assert!(probes.is_current(second));
        probes.cancel();
        assert!(!probes.is_current(second));
    }

    #[test]
    fn changed_key_from_the_user_file_says_how_to_fix_it() -> Result<(), Box<dyn std::error::Error>>
    {
        const BLOB: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
        let dir = Scratch::new("changed")?;
        let user = dir.0.join("user_known_hosts");
        std::fs::write(
            &user,
            format!("host ssh-ed25519 {BLOB}\n[host]:2222 ssh-ed25519 {BLOB}\n"),
        )?;
        let mut known = KnownHosts::load_with_user(&dir.0.join("known_hosts"), Some(&user))?;
        let offered = key("ssh-ed25519", "SHA256:new");
        let text = changed_notice(&known, "host", 22, &offered);
        assert!(
            text.contains("CHANGED") && text.contains("SHA256:new"),
            "{text}"
        );
        assert!(text.contains("~/.ssh/known_hosts"), "{text}");
        assert!(text.contains("ssh-keygen -R host"), "{text}");
        let text = changed_notice(&known, "host", 2222, &offered);
        assert!(text.contains("ssh-keygen -R '[host]:2222'"), "{text}");
        // A key in DuskTerm's own file: no hint about the user's file.
        known.trust_key("own", 22, &key("ssh-ed25519", "SHA256:own"))?;
        let text = changed_notice(&known, "own", 22, &offered);
        assert!(text.contains("CHANGED"), "{text}");
        assert!(!text.contains("known_hosts"), "{text}");
        Ok(())
    }
}
