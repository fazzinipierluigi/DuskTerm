//! Tabby's jump hosts: before the target, each host of the chain gets its key checked (and
//! trusted when asked) and its credentials resolved, from the first host to connect to.

use crate::palette::{PaletteItem, PaletteKind};
use crate::ssh::known_hosts_path;
use crate::workspace::Workspace;
use dt_config::ProfileConfig;
use dt_core::i18n::tr;
use dt_mod_ssh::{
    HostKeyStatus, JumpHost, KnownHosts, SshAuth, SshConfig, SshTarget, probe_host_key_via,
};
use gpui::{Context, Window};
use std::collections::VecDeque;
use zeroize::Zeroizing;

/// The palette id prefix of a jump host's trust answer.
pub(crate) const JUMP_TRUST: &str = "jump-trust";

/// The jump hosts of the connection being prepared.
#[derive(Default)]
pub(crate) struct JumpState {
    /// Hosts still to check, the next one first.
    pending: VecDeque<ProfileConfig>,
    /// Hosts ready to use, the first one to connect first.
    resolved: Vec<(ProfileConfig, SshAuth)>,
}

fn target_of(profile: &ProfileConfig) -> Option<SshTarget> {
    profile.ssh.as_ref().map(|ssh| SshTarget {
        host: ssh.host.clone(),
        port: ssh.port,
        user: ssh.user.clone(),
    })
}

impl Workspace {
    /// Starts checking the jump hosts of `id`. Returns false when it has none.
    pub(crate) fn start_jump_chain(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.ssh_queue.jump.is_some() {
            return false;
        }
        match dt_core::jump::jump_chain(&self.config, id) {
            Ok(chain) if chain.is_empty() => false,
            Ok(chain) => {
                self.ssh_queue.jump = Some(JumpState {
                    pending: chain.into(),
                    ..JumpState::default()
                });
                self.next_jump_host(window, cx);
                true
            }
            Err(error) => {
                self.ssh_queue.jump = None;
                crate::ssh::notice(self, format!("SSH: {error}"), window, cx);
                true
            }
        }
    }

    /// The resolved chain, for connecting or probing through it.
    pub(crate) fn jump_host(&self) -> Option<JumpHost> {
        let state = self.ssh_queue.jump.as_ref()?;
        let known = if self.config.ssh.verify_host_keys {
            KnownHosts::load(&known_hosts_path()).ok()?
        } else {
            KnownHosts::accept_any()
        };
        let mut chain: Option<JumpHost> = None;
        for (profile, auth) in &state.resolved {
            let target = target_of(profile)?;
            chain = Some(JumpHost {
                config: SshConfig {
                    target,
                    auth: auth.clone(),
                    cols: 0,
                    rows: 0,
                    forwards: Vec::new(),
                    agent_forward: None,
                    x11: None,
                    prompter: None,
                    jump: chain.map(Box::new),
                },
                known: known.clone(),
            });
        }
        chain
    }

    /// Checks the next host's key through the hosts before it, or goes on to the target.
    fn next_jump_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hop) = self
            .ssh_queue
            .jump
            .as_ref()
            .and_then(|state| state.pending.front().cloned())
        else {
            // Every jump host is ready: the target's key is checked through them.
            if let Some(profile) = self.pending_ssh.take() {
                self.check_host_key(profile, window, cx);
            }
            return;
        };
        let Some(target) = target_of(&hop) else {
            return;
        };
        let through = self.jump_host();
        let ticket = self.ssh_probes.start();
        cx.spawn_in(window, async move |this, cx| {
            let (host, port) = (target.host.clone(), target.port);
            let probed = cx
                .background_executor()
                .spawn(async move { probe_host_key_via(through.as_ref(), &host, port) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.ssh_probes.is_current(ticket) {
                    return;
                }
                match probed {
                    Ok(fingerprint) => this.on_jump_fingerprint(&hop, &fingerprint, window, cx),
                    Err(error) => {
                        this.ssh_queue.jump = None;
                        crate::ssh::notice(this, format!("SSH {}: {error}", hop.name), window, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn on_jump_fingerprint(
        &mut self,
        hop: &ProfileConfig,
        fingerprint: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = target_of(hop) else {
            return;
        };
        if !self.config.ssh.verify_host_keys {
            return self.resolve_jump_credentials(window, cx);
        }
        let known = match KnownHosts::load(&known_hosts_path()) {
            Ok(known) => known,
            Err(error) => {
                self.ssh_queue.jump = None;
                return crate::ssh::notice(self, format!("SSH: {error}"), window, cx);
            }
        };
        match known.status(&target.host, target.port, fingerprint) {
            HostKeyStatus::Known => self.resolve_jump_credentials(window, cx),
            HostKeyStatus::Changed => {
                self.ssh_queue.jump = None;
                crate::ssh::notice(
                    self,
                    format!(
                        "The key of {} CHANGED. Connection refused: {fingerprint}",
                        target.host
                    ),
                    window,
                    cx,
                );
            }
            HostKeyStatus::Unknown => {
                // Cancel comes first, so a stray Enter never trusts a key.
                let items = vec![
                    PaletteItem {
                        id: String::new(),
                        title: tr("Cancel").to_owned(),
                        detail: None,
                    },
                    PaletteItem {
                        id: format!("{JUMP_TRUST}:{fingerprint}"),
                        title: format!("Trust {}:{} ({})", target.host, target.port, hop.name),
                        detail: Some(fingerprint.to_owned()),
                    },
                ];
                self.open_overlay(PaletteKind::SshTrust, items, String::new(), window, cx);
            }
        }
    }

    /// The answer to a jump host's trust prompt.
    pub(crate) fn on_jump_trust(
        &mut self,
        fingerprint: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self
            .ssh_queue
            .jump
            .as_ref()
            .and_then(|state| state.pending.front())
            .and_then(target_of)
        else {
            return;
        };
        let trusted = KnownHosts::load(&known_hosts_path())
            .map_err(|error| error.to_string())
            .and_then(|mut known| {
                known
                    .trust(&target.host, target.port, fingerprint)
                    .map_err(|error| error.to_string())
            });
        match trusted {
            Ok(()) => self.resolve_jump_credentials(window, cx),
            Err(error) => {
                self.ssh_queue.jump = None;
                crate::ssh::notice(self, format!("SSH: {error}"), window, cx);
            }
        }
    }

    /// The jump host's key file, the agent, its saved password, or a typed one, as Tabby.
    fn resolve_jump_credentials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hop) = self
            .ssh_queue
            .jump
            .as_ref()
            .and_then(|state| state.pending.front().cloned())
        else {
            return;
        };
        let Some(ssh) = hop.ssh.clone() else {
            return;
        };
        if ssh.auth != Some(dt_config::SshAuth::Password)
            && let Some(file) = ssh.private_keys.first()
        {
            if let Ok(pem) = std::fs::read_to_string(file) {
                let auth = SshAuth::Key {
                    pem: Zeroizing::new(pem),
                    passphrase: None,
                };
                return self.jump_host_ready(auth, window, cx);
            }
            self.ssh_queue.jump = None;
            return crate::ssh::notice(
                self,
                format!("SSH {}: the private key file cannot be read", hop.name),
                window,
                cx,
            );
        }
        let agent = match ssh.auth {
            Some(dt_config::SshAuth::Agent) | None => dt_mod_ssh::agent_socket(),
            _ => None,
        };
        if let Some(socket) = agent {
            return self.jump_host_ready(SshAuth::Agent { socket }, window, cx);
        }
        let Some(target) = target_of(&hop) else {
            return;
        };
        self.load_password(
            target,
            window,
            cx,
            Box::new(move |this, saved, window, cx| match saved {
                Some(password) => this.jump_host_ready(SshAuth::Password(password), window, cx),
                None => this.open_overlay(
                    PaletteKind::JumpPassword,
                    Vec::new(),
                    String::new(),
                    window,
                    cx,
                ),
            }),
        );
    }

    /// A password typed for the jump host being prepared.
    pub(crate) fn on_jump_password(
        &mut self,
        password: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_host_ready(
            SshAuth::Password(Zeroizing::new(password.to_owned())),
            window,
            cx,
        );
    }

    fn jump_host_ready(&mut self, auth: SshAuth, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.ssh_queue.jump.as_mut()
            && let Some(hop) = state.pending.pop_front()
        {
            state.resolved.push((hop, auth));
        }
        self.next_jump_host(window, cx);
    }
}
