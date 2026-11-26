//! Containers and virtual machines: "Containers: Open" lists the running guests of every runtime
//! found on this machine's `PATH` and on the focused SSH tab's host (one exec that finds them
//! with `command -v`), and the profile selector offers this machine's guests. A local guest
//! opens with its runtime's CLI and no shell between; a host's guest opens in a new SSH tab
//! whose command is the CLI line, quoted for the remote shell. Lists run off the UI thread
//! with a time limit, and a runtime whose list fails shows its error line in the list.

use std::path::PathBuf;
use std::time::Duration;

use dt_core::i18n::{tr, tr_with};
use dt_core::selector::SelectorOption;
use dt_mod_docker::runtimes::{self, Guest, Listing, Runtime};
use gpui::{Context, Window};

use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;

/// How long one runtime's list may take, here or on a host.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// List output beyond this is cut.
const LIST_LIMIT: usize = 256 * 1024;
/// Error output beyond this is not read.
const ERROR_LIMIT: usize = 16 * 1024;
/// Palette ids: a guest of this machine, or of the host in [`Workspace::container_host`].
const LOCAL: &str = "local:";
const HOST: &str = "host:";
/// Profile selector ids of this machine's guests.
pub(crate) const SELECTOR: &str = "container:";

/// What the focused SSH tab's host answered.
#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
enum HostList {
    Runtimes(Vec<(Runtime, Listing)>),
    /// The channel failed or timed out.
    Failed,
}

/// `<binary>:<id>\t<name>`: enough to open the guest and title its tab. A tab cannot be in an
/// id or a name ([`runtimes::parse_list`] drops control characters).
fn guest_key(guest: &Guest) -> String {
    format!(
        "{}:{}\t{}",
        runtimes::binary(guest.runtime),
        guest.id,
        guest.name
    )
}

fn parse_guest_key(key: &str) -> Option<Guest> {
    let (binary, rest) = key.split_once(':')?;
    let (id, name) = rest.split_once('\t')?;
    Some(Guest {
        runtime: Runtime::from_binary(binary)?,
        id: id.to_owned(),
        name: name.to_owned(),
        detail: String::new(),
    })
}

/// The runtimes on this machine's `PATH`, with their CLI.
fn local_runtimes() -> Vec<(Runtime, PathBuf)> {
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    runtimes::ALL
        .into_iter()
        .filter_map(|runtime| runtimes::find_binary(&path, runtime).map(|cli| (runtime, cli)))
        .collect()
}

/// Runs one runtime's list, killed after [`LIST_TIMEOUT`].
fn list_one(runtime: Runtime, cli: &PathBuf) -> Listing {
    use std::io::Read as _;
    let spawned = std::process::Command::new(cli)
        .args(runtimes::list_args(runtime))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => return Listing::Failed(error.to_string()),
    };
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Listing::Failed(tr("the command failed").to_owned());
    };
    let (send, output) = std::sync::mpsc::channel();
    // The reads run apart, so a CLI that hangs (a daemon that does not answer) is killed at
    // the deadline.
    let reader = std::thread::Builder::new()
        .name("dt-containers-ls".to_owned())
        .spawn(move || {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let _ = stdout.take(LIST_LIMIT as u64).read_to_end(&mut out);
            let _ = stderr.take(ERROR_LIMIT as u64).read_to_end(&mut err);
            let _ = send.send((out, err));
        });
    let answer = match reader {
        Ok(_) => output.recv_timeout(LIST_TIMEOUT).ok(),
        Err(error) => {
            tracing::debug!(%error, "could not read a container list");
            None
        }
    };
    let Some((out, err)) = answer else {
        let _ = child.kill();
        let _ = child.wait();
        return Listing::Failed(tr("The command timed out").to_owned());
    };
    let success = child.wait().is_ok_and(|status| status.success());
    runtimes::listing(runtime, success, &out, &err)
}

/// Every local runtime's list, the runtimes run side by side.
async fn list_local(cx: &gpui::BackgroundExecutor) -> Vec<(Runtime, Listing)> {
    let jobs: Vec<_> = local_runtimes()
        .into_iter()
        .map(|(runtime, cli)| cx.spawn(async move { (runtime, list_one(runtime, &cli)) }))
        .collect();
    futures::future::join_all(jobs).await
}

/// Writes a containers notice for the real-key flows, then shows it.
fn notice(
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

/// The runtime, the image or VMID, and where the guest runs.
fn detail(guest: &Guest, place: &str) -> String {
    let mut parts = vec![guest.runtime.label()];
    if !guest.detail.is_empty() {
        parts.push(&guest.detail);
    }
    parts.push(place);
    parts.join(" · ")
}

/// Palette rows for one place: its guests, then a row per runtime whose list failed.
fn rows(items: &mut Vec<PaletteItem>, prefix: &str, place: &str, lists: Vec<(Runtime, Listing)>) {
    let mut failed = Vec::new();
    for (runtime, listing) in lists {
        match listing {
            Listing::Guests(guests) => {
                items.extend(guests.iter().map(|guest| PaletteItem {
                    id: format!("{prefix}{}", guest_key(guest)),
                    title: guest.name.clone(),
                    detail: Some(detail(guest, place)),
                }));
            }
            // Not a guest: choosing it does nothing.
            Listing::Failed(error) => failed.push(PaletteItem {
                id: String::new(),
                title: format!("{}: {}", runtime.label(), tr(&error)),
                detail: Some(place.to_owned()),
            }),
        }
    }
    items.extend(failed);
}

impl Workspace {
    /// "Containers: Open": lists here and on the focused SSH tab's host, both off the UI
    /// thread, then offers every running guest and every runtime error.
    pub(crate) fn list_guests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.container_host = None;
        let executor = cx.background_executor().clone();
        let local = cx
            .background_executor()
            .spawn(async move { list_local(&executor).await });
        #[cfg(feature = "ssh")]
        let host = self.focused_host(cx).map(|(profile, session)| {
            let answer = crate::ssh_exec::output(
                session,
                runtimes::host_list_command(),
                // Every runtime may take its own time.
                LIST_TIMEOUT * 2,
                LIST_LIMIT,
            );
            let place = crate::ssh::pending_target(&profile).map_or_else(
                || profile.name.clone(),
                |target| format!("{}@{}", target.user, target.host),
            );
            self.container_host = Some(profile.id);
            (place, answer)
        });
        cx.spawn_in(window, async move |this, cx| {
            let local = local.await;
            #[cfg(feature = "ssh")]
            let remote = match host {
                Some((place, answer)) => {
                    // The exec thread keeps its own deadline; this one only guards the wait,
                    // so this machine's guests are offered whatever the host does.
                    let patience =
                        LIST_TIMEOUT * 2 + crate::ssh_exec::CLOSE_WAIT + Duration::from_secs(1);
                    let timer = cx.background_executor().timer(patience);
                    let answer = futures::select_biased! {
                        answer = futures::FutureExt::fuse(answer) => answer.ok(),
                        () = futures::FutureExt::fuse(timer) => None,
                    };
                    let list = match answer {
                        Some(Ok(out)) => HostList::Runtimes(runtimes::parse_host_lists(
                            &String::from_utf8_lossy(&out),
                        )),
                        Some(Err(crate::ssh_exec::ExecError::Failed(reason))) => {
                            tracing::debug!(%reason, "the container list on the host failed");
                            HostList::Failed
                        }
                        Some(Err(crate::ssh_exec::ExecError::TimedOut)) | None => {
                            tracing::debug!("the container list on the host timed out");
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
                this.offer_guests(local, remote, window, cx);
            });
        })
        .detach();
    }

    fn offer_guests(
        &mut self,
        local: Vec<(Runtime, Listing)>,
        remote: Option<(String, HostList)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut items = Vec::new();
        let mut runtimes_seen = !local.is_empty();
        rows(&mut items, LOCAL, tr("Local"), local);
        if let Some((place, list)) = remote {
            match list {
                HostList::Runtimes(lists) => {
                    runtimes_seen |= !lists.is_empty();
                    rows(&mut items, HOST, &place, lists);
                }
                HostList::Failed => {
                    runtimes_seen = true;
                    items.push(PaletteItem {
                        id: String::new(),
                        title: tr_with(
                            "Could not list the containers of {host}",
                            &[("host", &place)],
                        ),
                        detail: None,
                    });
                }
            }
        }
        if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_CONTAINERS") {
            let rows: Vec<String> = items
                .iter()
                .map(|item| format!("{}|{}", item.title, item.detail.as_deref().unwrap_or("")))
                .collect();
            let _ = std::fs::write(path, rows.join("\n"));
        }
        if !runtimes_seen {
            notice(self, tr("No container runtime found"), window, cx);
            return;
        }
        if items.is_empty() {
            notice(self, tr("No running containers."), window, cx);
            return;
        }
        self.open_overlay(PaletteKind::DockerPick, items, String::new(), window, cx);
    }

    /// Opens a guest chosen in the palette or the profile selector.
    pub(crate) fn open_guest(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(guest) = id
            .strip_prefix(LOCAL)
            .or_else(|| id.strip_prefix(SELECTOR))
            .and_then(parse_guest_key)
        {
            self.open_local_guest(&guest, window, cx);
        } else if let Some(guest) = id.strip_prefix(HOST).and_then(parse_guest_key)
            && let Some(host) = self.container_host.take()
        {
            self.open_host_guest(&host, &guest, window, cx);
        }
    }

    /// A new tab running the local CLI that opens `guest`, no shell between.
    fn open_local_guest(&mut self, guest: &Guest, window: &mut Window, cx: &mut Context<Self>) {
        let cli =
            std::env::var_os("PATH").and_then(|path| runtimes::find_binary(&path, guest.runtime));
        let Some(cli) = cli else {
            notice(
                self,
                &tr_with(
                    "{runtime} is not installed",
                    &[("runtime", guest.runtime.label())],
                ),
                window,
                cx,
            );
            return;
        };
        let program = cli
            .to_str()
            .map_or_else(|| runtimes::binary(guest.runtime).to_owned(), str::to_owned);
        let options = crate::pane::PaneOptions {
            command: Some(dt_pty::CommandSpec::new(
                program,
                runtimes::open_args(guest),
            )),
            title: Some(guest.name.clone()),
            ..crate::pane::PaneOptions::default()
        };
        self.open_tab(options, window, cx);
    }

    /// A new tab on the SSH profile `host` running the CLI line that opens `guest`.
    #[cfg_attr(not(feature = "ssh"), allow(clippy::unused_self))]
    fn open_host_guest(
        &mut self,
        host: &str,
        guest: &Guest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "ssh")]
        if let Some(profile) = self
            .profiles()
            .into_iter()
            .find(|profile| profile.id == host && profile.ssh.is_some())
        {
            let command = runtimes::shell_command(guest);
            self.begin_ssh_command(profile, Some(command), window, cx);
        }
        #[cfg(not(feature = "ssh"))]
        let _ = (host, guest, window, cx);
    }

    /// Adds this machine's running guests to the open profile selector, once the lists answer.
    /// Nothing runs while the module is off.
    pub(crate) fn add_container_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.module_enabled(dt_mod_docker::ID) {
            return;
        }
        let Some(selector) = self.selector_view().map(|selector| selector.downgrade()) else {
            return;
        };
        let executor = cx.background_executor().clone();
        let lists = cx
            .background_executor()
            .spawn(async move { list_local(&executor).await });
        cx.spawn_in(window, async move |this, cx| {
            let options: Vec<SelectorOption> = lists
                .await
                .into_iter()
                .filter_map(|(_, listing)| match listing {
                    Listing::Guests(guests) => Some(guests),
                    Listing::Failed(_) => None,
                })
                .flatten()
                .map(|guest| SelectorOption {
                    id: format!("{SELECTOR}{}", guest_key(&guest)),
                    name: format!("{}: {}", guest.runtime.label(), guest.name),
                    group: Some(tr("Containers").to_owned()),
                    icon: Some(
                        match guest.runtime {
                            Runtime::Docker | Runtime::Podman => "fab fa-docker",
                            Runtime::Incus | Runtime::Lxc | Runtime::ProxmoxCt => "fas fa-box",
                            Runtime::Virsh | Runtime::ProxmoxVm => "fas fa-server",
                        }
                        .to_owned(),
                    ),
                    weight: 3,
                    ..SelectorOption::default()
                })
                .collect();
            if options.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, _, cx| {
                // The selector may have closed, or another opened, while the lists answered.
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn guest_keys_round_trip() {
        let guest = Guest {
            runtime: Runtime::ProxmoxVm,
            id: "200".to_owned(),
            name: "win 11:x".to_owned(),
            detail: "200".to_owned(),
        };
        let back = parse_guest_key(&guest_key(&guest)).unwrap();
        assert_eq!(
            (back.runtime, back.id.as_str()),
            (Runtime::ProxmoxVm, "200")
        );
        assert_eq!(back.name, "win 11:x");
        assert!(parse_guest_key("nosuch:1\tx").is_none());
    }

    #[test]
    fn failed_runtimes_are_rows_after_the_guests() {
        let mut items = Vec::new();
        rows(
            &mut items,
            LOCAL,
            "here",
            vec![
                (Runtime::Docker, Listing::Failed("daemon down".to_owned())),
                (
                    Runtime::Podman,
                    Listing::Guests(vec![Guest {
                        runtime: Runtime::Podman,
                        id: "ab".to_owned(),
                        name: "db".to_owned(),
                        detail: "postgres".to_owned(),
                    }]),
                ),
            ],
        );
        assert_eq!(items[0].title, "db");
        assert_eq!(items[0].detail.as_deref(), Some("Podman · postgres · here"));
        assert_eq!(items[1].title, "Docker: daemon down");
        assert_eq!(items[1].id, "");
    }
}
