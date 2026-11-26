//! tmux sessions: "tmux: Attach session" lists the sessions of this machine and of the focused
//! SSH tab's host, "tmux: New session" creates one on that host or here, and the profile
//! selector offers this machine's sessions. Local tmux is found on `PATH` and run without a
//! shell; a host's tmux runs through the SSH profile with `SshConfig.command`, quoted by
//! `dt_mod_tmux::shell_command`. Lists run off the UI thread with a time limit.

use std::path::PathBuf;
use std::time::Duration;

use dt_core::i18n::{tr, tr_with};
use dt_core::selector::SelectorOption;
use dt_mod_tmux::Session;
use gpui::{Context, Window};

use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;

/// How long a `tmux ls` may take, here or on a host.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// `tmux ls` output beyond this is cut: a few thousand sessions.
const LIST_LIMIT: usize = 256 * 1024;
/// Palette ids: a session of this machine, or of the host in [`Workspace::tmux_host`].
const LOCAL: &str = "local:";
const HOST: &str = "host:";
/// Profile selector ids of this machine's sessions.
pub(crate) const SELECTOR: &str = "tmux:";

/// Variables a tmux inside a tmux would read as "nested": `DuskTerm` may itself run in tmux.
pub(crate) const NESTED: [&str; 2] = ["TMUX", "TMUX_PANE"];

/// What the focused SSH tab's host answered.
#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
enum HostList {
    Sessions(Vec<Session>),
    NotInstalled,
    /// The channel failed or timed out.
    Failed,
}

/// The local `tmux`, from `PATH`, without starting a shell.
pub(crate) fn local_tmux() -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|path| dt_mod_tmux::find_tmux(&path))
}

/// Why a local list has no sessions.
enum LocalList {
    NotInstalled,
    Sessions(Vec<Session>),
}

/// Runs `tmux ls` here, killed after [`LIST_TIMEOUT`]. No server running is an empty list.
fn list_local() -> LocalList {
    use std::io::Read as _;
    let Some(tmux) = local_tmux() else {
        return LocalList::NotInstalled;
    };
    let spawned = std::process::Command::new(&tmux)
        .args(dt_mod_tmux::LIST_ARGS)
        .env_remove(NESTED[0])
        .env_remove(NESTED[1])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            tracing::debug!(%error, "tmux ls did not start");
            return LocalList::NotInstalled;
        }
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return LocalList::Sessions(Vec::new());
    };
    let (send, output) = std::sync::mpsc::channel();
    // The read runs apart, so a tmux that hangs is killed at the deadline.
    let reader = std::thread::Builder::new()
        .name("dt-tmux-ls".to_owned())
        .spawn(move || {
            let mut out = Vec::new();
            let _ = stdout.take(LIST_LIMIT as u64).read_to_end(&mut out);
            let _ = send.send(out);
        });
    let out = match reader {
        Ok(_) => output.recv_timeout(LIST_TIMEOUT).ok(),
        Err(error) => {
            tracing::debug!(%error, "could not read tmux ls");
            None
        }
    };
    if out.is_none() {
        tracing::debug!("tmux ls timed out");
        let _ = child.kill();
    }
    let _ = child.wait();
    LocalList::Sessions(out.map_or_else(Vec::new, |out| {
        dt_mod_tmux::parse_ls(&String::from_utf8_lossy(&out))
    }))
}

/// Writes a tmux notice for the real-key flows, then shows it.
pub(crate) fn notice(
    workspace: &mut Workspace,
    message: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_NOTICE") {
        let _ = std::fs::write(path, message);
    }
    let items = vec![PaletteItem {
        id: String::new(),
        title: message.to_owned(),
        detail: None,
    }];
    workspace.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
}

/// Where the session runs, and whether a client is attached to it.
fn detail(place: &str, session: &Session) -> String {
    let mut detail = place.to_owned();
    if session.attached {
        detail.push_str(" · ");
        detail.push_str(tr("attached"));
    }
    detail
}

impl Workspace {
    /// The SSH profile of the focused tab, while its connection is open.
    #[cfg(feature = "ssh")]
    fn focused_host(
        &self,
        cx: &gpui::App,
    ) -> Option<(
        dt_core::profiles::Profile,
        std::sync::Arc<dt_mod_ssh::SshSession>,
    )> {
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

    /// "tmux: Attach session": lists here and on the focused SSH tab's host, both off the UI
    /// thread, then offers every session found.
    pub(crate) fn list_tmux(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tmux_control_pick = false;
        self.list_sessions(window, cx);
    }

    /// "tmux: Attach in control mode": the same list; the chosen session opens as tabs.
    pub(crate) fn list_tmux_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tmux_control_pick = true;
        self.list_sessions(window, cx);
    }

    fn list_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tmux_host = None;
        let local = cx.background_executor().spawn(async move { list_local() });
        #[cfg(feature = "ssh")]
        let host = self.focused_host(cx).map(|(profile, session)| {
            let answer = crate::ssh_exec::output(
                session,
                dt_mod_tmux::host_list_command(),
                LIST_TIMEOUT,
                LIST_LIMIT,
            );
            let place = crate::ssh::pending_target(&profile).map_or_else(
                || profile.name.clone(),
                |target| format!("{}@{}", target.user, target.host),
            );
            self.tmux_host = Some(profile.id);
            (place, answer)
        });
        cx.spawn_in(window, async move |this, cx| {
            let local = local.await;
            #[cfg(feature = "ssh")]
            let remote = match host {
                Some((place, answer)) => {
                    // The exec thread keeps its own deadline; this one only guards the wait,
                    // so this machine's sessions are offered whatever the host does.
                    let patience =
                        LIST_TIMEOUT + crate::ssh_exec::CLOSE_WAIT + Duration::from_secs(1);
                    let timer = cx.background_executor().timer(patience);
                    let answer = futures::select_biased! {
                        answer = futures::FutureExt::fuse(answer) => answer.ok(),
                        () = futures::FutureExt::fuse(timer) => None,
                    };
                    let list = match answer {
                        Some(Ok(out)) => dt_mod_tmux::parse_host_ls(&String::from_utf8_lossy(&out))
                            .map_or(HostList::NotInstalled, HostList::Sessions),
                        Some(Err(crate::ssh_exec::ExecError::Failed(reason))) => {
                            tracing::debug!(%reason, "tmux ls on the host failed");
                            HostList::Failed
                        }
                        Some(Err(crate::ssh_exec::ExecError::TimedOut)) | None => {
                            tracing::debug!("tmux ls on the host timed out");
                            HostList::Failed
                        }
                    };
                    Some((place, list))
                }
                None => None,
            };
            #[cfg(not(feature = "ssh"))]
            let remote = None;
            let _ = this.update_in(cx, |this, window, cx| {
                this.offer_tmux(local, remote, window, cx);
            });
        })
        .detach();
    }

    fn offer_tmux(
        &mut self,
        local: LocalList,
        remote: Option<(String, HostList)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut items = Vec::new();
        let installed = matches!(local, LocalList::Sessions(_));
        if let LocalList::Sessions(sessions) = local {
            let place = tr("Local");
            items.extend(sessions.iter().map(|session| PaletteItem {
                id: format!("{LOCAL}{}", session.name),
                title: dt_mod_tmux::display_name(&session.name),
                detail: Some(detail(place, session)),
            }));
        }
        let had_host = remote.is_some();
        // A host that has no tmux or did not answer is said so, in the list or alone.
        let mut host_problem = None;
        if let Some((place, list)) = remote {
            match list {
                HostList::Sessions(sessions) => {
                    items.extend(sessions.iter().map(|session| PaletteItem {
                        id: format!("{HOST}{}", session.name),
                        title: dt_mod_tmux::display_name(&session.name),
                        detail: Some(detail(&place, session)),
                    }));
                }
                HostList::NotInstalled => {
                    host_problem = Some(tr_with(
                        "tmux is not installed on {host}",
                        &[("host", &place)],
                    ));
                }
                HostList::Failed => {
                    host_problem = Some(tr_with(
                        "Could not list the tmux sessions of {host}",
                        &[("host", &place)],
                    ));
                }
            }
        }
        if items.is_empty() {
            let message = match host_problem {
                Some(problem) => problem,
                None if installed || had_host => tr("No tmux sessions.").to_owned(),
                None => tr("tmux is not installed").to_owned(),
            };
            notice(self, &message, window, cx);
            return;
        }
        if let Some(problem) = host_problem {
            // Not a session: choosing it does nothing.
            items.push(PaletteItem {
                id: String::new(),
                title: problem,
                detail: None,
            });
        }
        self.open_overlay(PaletteKind::TmuxPick, items, String::new(), window, cx);
    }

    /// "tmux: New session": asks the name. The session is made on the focused SSH tab's host,
    /// else here, which needs tmux on `PATH`.
    pub(crate) fn ask_tmux_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "ssh")]
        let host = self.focused_host(cx).map(|(profile, _)| profile.id);
        #[cfg(not(feature = "ssh"))]
        let host: Option<String> = None;
        if host.is_none() && local_tmux().is_none() {
            notice(self, tr("tmux is not installed"), window, cx);
            return;
        }
        self.tmux_host = host;
        self.open_overlay(PaletteKind::TmuxName, Vec::new(), String::new(), window, cx);
    }

    /// Creates the session `name` (empty: tmux numbers it) where [`Self::ask_tmux_name`] chose.
    pub(crate) fn new_tmux(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        // An unnamed session gets a name, so a reconnect finds it again instead of making
        // another.
        let generated;
        let name = if name.is_empty() {
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| {
                    u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
                });
            generated = dt_mod_tmux::generated_name(seed);
            generated.as_str()
        } else {
            name
        };
        let args = dt_mod_tmux::new_args(Some(name));
        match self.tmux_host.take() {
            Some(host) => self.open_host_tmux(&host, &args, window, cx),
            None => self.open_local_tmux(args, window, cx),
        }
    }

    /// Attaches a session chosen in the palette or the profile selector.
    pub(crate) fn attach_tmux(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.tmux_control_pick) {
            if let Some(name) = id.strip_prefix(LOCAL) {
                self.attach_tmux_control(name, None, window, cx);
            } else if let Some(name) = id.strip_prefix(HOST)
                && let Some(host) = self.tmux_host.take()
            {
                self.attach_tmux_control(name, Some(&host), window, cx);
            }
            return;
        }
        if let Some(name) = id.strip_prefix(LOCAL).or_else(|| id.strip_prefix(SELECTOR)) {
            self.open_local_tmux(dt_mod_tmux::attach_args(name), window, cx);
        } else if let Some(name) = id.strip_prefix(HOST)
            && let Some(host) = self.tmux_host.take()
        {
            self.open_host_tmux(&host, &dt_mod_tmux::attach_args(name), window, cx);
        }
    }

    /// A new tab running the local tmux with `args`, no shell between.
    fn open_local_tmux(&mut self, args: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tmux) = local_tmux() else {
            notice(self, tr("tmux is not installed"), window, cx);
            return;
        };
        let program = tmux
            .to_str()
            .map_or_else(|| "tmux".to_owned(), str::to_owned);
        let mut command = dt_pty::CommandSpec::new(program, args);
        command.env_remove = NESTED.iter().map(|name| (*name).to_owned()).collect();
        let options = crate::pane::PaneOptions {
            command: Some(command),
            cwd: self
                .active_pane()
                .and_then(|pane| pane.read(cx).cwd().map(PathBuf::from)),
            title: Some("tmux".to_owned()),
            ..crate::pane::PaneOptions::default()
        };
        self.open_tab(options, window, cx);
    }

    /// A new tab on the SSH profile `host` running its tmux with `args`.
    #[cfg_attr(not(feature = "ssh"), allow(clippy::unused_self))]
    fn open_host_tmux(
        &mut self,
        host: &str,
        args: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "ssh")]
        if let Some(profile) = self
            .profiles()
            .into_iter()
            .find(|profile| profile.id == host && profile.ssh.is_some())
        {
            let command = dt_mod_tmux::shell_command(args);
            self.begin_ssh_command(profile, Some(command), window, cx);
        }
        #[cfg(not(feature = "ssh"))]
        let _ = (host, args, window, cx);
    }

    /// Adds this machine's tmux sessions to the open profile selector, once `tmux ls` answers.
    /// Nothing runs while the module is off.
    pub(crate) fn add_tmux_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.module_enabled(dt_mod_tmux::ID) {
            return;
        }
        let Some(selector) = self.selector_view().map(|selector| selector.downgrade()) else {
            return;
        };
        let list = cx.background_executor().spawn(async move { list_local() });
        cx.spawn_in(window, async move |this, cx| {
            let LocalList::Sessions(sessions) = list.await else {
                return;
            };
            if sessions.is_empty() {
                return;
            }
            let options: Vec<SelectorOption> = sessions
                .iter()
                .map(|session| SelectorOption {
                    id: format!("{SELECTOR}{}", session.name),
                    name: format!("tmux: {}", dt_mod_tmux::display_name(&session.name)),
                    group: Some("tmux".to_owned()),
                    icon: Some("fas fa-terminal".to_owned()),
                    weight: 3,
                    ..SelectorOption::default()
                })
                .collect();
            let _ = this.update_in(cx, |this, _, cx| {
                // The selector may have closed, or another opened, while tmux answered.
                let current = this.selector_view();
                if let (Some(open), Some(asked)) = (current, selector.upgrade())
                    && open == asked
                {
                    crate::profile_launcher::add_options(&open, options, cx);
                }
            });
        })
        .detach();
    }
}
