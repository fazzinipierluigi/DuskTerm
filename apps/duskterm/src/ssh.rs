//! SSH profile flow: verify the server key, ask for credentials, open a pane.

use crate::palette::{PaletteItem, PaletteKind};
use crate::pane::{CancelCheck, Connector, PaneOptions};
use crate::workspace::Workspace;
use dt_config::config_dir;
use dt_core::profiles::Profile;
use dt_mod_ssh::{
    HostKeyStatus, KnownHosts, SshAuth, SshConfig, SshSession, SshTarget, probe_host_key,
};
use dt_pty::{PtySink, TerminalBackend};
use gpui::{Context, Window};
use std::sync::Arc;
use zeroize::Zeroizing;

const TRUST: &str = "trust";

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

fn known_hosts_path() -> std::path::PathBuf {
    config_dir().join("known_hosts")
}

fn notice(
    workspace: &mut Workspace,
    message: String,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.pending_ssh = None;
    let items = vec![PaletteItem {
        id: String::new(),
        title: message,
        detail: None,
    }];
    workspace.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
}

fn connector(
    target: SshTarget,
    password: Option<Zeroizing<String>>,
    key_file: Option<String>,
) -> Connector {
    Arc::new(
        move |cols, rows, sink: Arc<dyn PtySink>, cancelled: CancelCheck| {
            let auth = if let Some(file) = &key_file {
                let pem = std::fs::read_to_string(file)
                    .map_err(|_| "the private key file cannot be read".to_owned())?;
                SshAuth::Key {
                    pem: Zeroizing::new(pem),
                    passphrase: None,
                }
            } else {
                SshAuth::Password(password.clone().unwrap_or_default())
            };
            // The store is read again here, so a key changed since the first check is still refused.
            let known = KnownHosts::load(&known_hosts_path()).map_err(|error| error.to_string())?;
            let config = SshConfig {
                target: target.clone(),
                auth,
                cols,
                rows,
            };
            let session = SshSession::connect_cancellable(config, &known, sink, cancelled)
                .map_err(|error| error.to_string())?;
            Ok(Arc::new(session) as Arc<dyn TerminalBackend>)
        },
    )
}

impl Workspace {
    /// Starts an SSH profile by checking the server key, without sending credentials.
    pub(crate) fn begin_ssh(
        &mut self,
        profile: Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ssh) = profile.ssh.clone() else {
            return;
        };
        self.pending_ssh = Some(profile);
        let ticket = self.ssh_probes.start();
        cx.spawn_in(window, async move |this, cx| {
            let (host, port) = (ssh.host.clone(), ssh.port);
            let probed = cx
                .background_executor()
                .spawn(async move { probe_host_key(&host, port) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.ssh_probes.is_current(ticket) {
                    return;
                }
                match probed {
                    Ok(fingerprint) => this.on_ssh_fingerprint(&fingerprint, window, cx),
                    Err(error) => notice(this, format!("SSH: {error}"), window, cx),
                }
            });
        })
        .detach();
    }

    fn on_ssh_fingerprint(
        &mut self,
        fingerprint: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ssh) = self
            .pending_ssh
            .as_ref()
            .and_then(|profile| profile.ssh.clone())
        else {
            return;
        };
        let known = match KnownHosts::load(&known_hosts_path()) {
            Ok(known) => known,
            Err(error) => return notice(self, format!("SSH: {error}"), window, cx),
        };
        match known.status(&ssh.host, ssh.port, fingerprint) {
            HostKeyStatus::Known => self.ask_ssh_credentials(window, cx),
            HostKeyStatus::Changed => notice(
                self,
                format!(
                    "The key of {} CHANGED. Connection refused: {fingerprint}",
                    ssh.host
                ),
                window,
                cx,
            ),
            HostKeyStatus::Unknown => {
                // Cancel comes first, so a stray Enter never trusts a key.
                let items = vec![
                    PaletteItem {
                        id: String::new(),
                        title: "Cancel".to_owned(),
                        detail: None,
                    },
                    PaletteItem {
                        id: format!("{TRUST}:{fingerprint}"),
                        title: format!("Trust {}:{}", ssh.host, ssh.port),
                        detail: Some(fingerprint.to_owned()),
                    },
                ];
                self.open_overlay(PaletteKind::SshTrust, items, String::new(), window, cx);
            }
        }
    }

    pub(crate) fn on_ssh_trust(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fingerprint) = id
            .strip_prefix(TRUST)
            .and_then(|rest| rest.strip_prefix(':'))
        else {
            self.pending_ssh = None;
            return;
        };
        let Some(ssh) = self
            .pending_ssh
            .as_ref()
            .and_then(|profile| profile.ssh.clone())
        else {
            return;
        };
        let trusted = KnownHosts::load(&known_hosts_path())
            .map_err(|error| error.to_string())
            .and_then(|mut known| {
                known
                    .trust(&ssh.host, ssh.port, fingerprint)
                    .map_err(|error| error.to_string())
            });
        match trusted {
            Ok(()) => self.ask_ssh_credentials(window, cx),
            Err(error) => notice(self, format!("SSH: {error}"), window, cx),
        }
    }

    fn ask_ssh_credentials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_key = self
            .pending_ssh
            .as_ref()
            .and_then(|p| p.ssh.as_ref())
            .is_some_and(|s| s.key_file.is_some());
        if has_key {
            self.open_ssh_pane(None, window, cx);
        } else {
            self.open_overlay(PaletteKind::Password, Vec::new(), String::new(), window, cx);
        }
    }

    pub(crate) fn on_ssh_password(
        &mut self,
        password: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_ssh_pane(Some(Zeroizing::new(password.to_owned())), window, cx);
    }

    fn open_ssh_pane(
        &mut self,
        password: Option<Zeroizing<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.pending_ssh.take() else {
            return;
        };
        let Some(ssh) = profile.ssh else {
            return;
        };
        let target = SshTarget {
            host: ssh.host,
            port: ssh.port,
            user: ssh.user,
        };
        let options = PaneOptions {
            connector: Some(connector(target, password, ssh.key_file)),
            profile_id: Some(profile.id),
            ..PaneOptions::default()
        };
        self.open_tab(options, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::ProbeTracker;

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
}
