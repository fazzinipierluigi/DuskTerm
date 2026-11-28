//! Tabby's jump hosts: before the target, each host of the chain gets its key checked (and
//! trusted when asked) and its credentials resolved, from the first host to connect to.

use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;
use dt_config::ProfileConfig;
use dt_core::i18n::{tr, tr_with};
use dt_mod_ssh::{
    HostKey, HostKeyStatus, JumpHost, KnownHosts, SshAuth, SshConfig, SshError, SshTarget,
    probe_host_key_via,
};
use gpui::{Context, Window};
use std::collections::VecDeque;
use zeroize::Zeroizing;

/// The palette id prefix of a jump host's trust answer.
pub(crate) const JUMP_TRUST: &str = "jump-trust";

/// The jump hosts of the connection being prepared.
#[derive(Default)]
pub(crate) struct JumpState {
    /// The profile these hosts lead to.
    profile_id: String,
    /// Hosts still to check, the next one first.
    pending: VecDeque<ProfileConfig>,
    /// Hosts ready to use, the first one to connect first.
    resolved: Vec<Resolved>,
    /// What the next host already tried.
    tried: Tried,
}

/// A jump host ready to use.
struct Resolved {
    profile: ProfileConfig,
    auth: SshAuth,
    /// What was tried before these credentials, or `None` when they were the only choice (a key
    /// file, the Agent method, a typed password), so a refusal ends the connection.
    guess: Option<Tried>,
}

/// The credentials a jump host already tried.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Tried {
    saved: bool,
    agent: bool,
}

/// The next credentials of a jump host without a usable key file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HopStep {
    /// The saved password; with none, the next step.
    Saved,
    /// The SSH agent's keys. `fixed` under Tabby's Agent method, where a refusal is final.
    Agent { fixed: bool },
    /// A typed password.
    Prompt,
}

/// Tabby's Auto for a jump host: its saved password first, then the agent, then a prompt, so a
/// jump host that needs a password gets it even while an agent runs.
fn hop_step(auth: Option<dt_config::SshAuth>, agent: bool, tried: Tried) -> HopStep {
    match auth {
        Some(dt_config::SshAuth::Agent) if agent => HopStep::Agent { fixed: true },
        _ if !tried.saved => HopStep::Saved,
        None if agent && !tried.agent => HopStep::Agent { fixed: false },
        _ => HopStep::Prompt,
    }
}

impl JumpState {
    /// The last host ready was refused: under Auto it goes back to the front to try its next
    /// credentials. Returns false when the refusal is final.
    fn take_back_refused(&mut self) -> bool {
        let Some(Resolved {
            guess: Some(tried), ..
        }) = self.resolved.last()
        else {
            return false;
        };
        let tried = *tried;
        let Some(last) = self.resolved.pop() else {
            return false;
        };
        let agent = matches!(last.auth, SshAuth::Agent { .. });
        self.tried = Tried {
            saved: tried.saved || !agent,
            agent: tried.agent || agent,
        };
        self.pending.push_front(last.profile);
        true
    }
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
        // The chain of this profile is being prepared: its hosts are ready.
        if self
            .ssh_queue
            .jump
            .as_ref()
            .is_some_and(|state| state.profile_id == id)
        {
            return false;
        }
        match dt_core::jump::jump_chain(&self.config, id) {
            Ok(chain) if chain.is_empty() => {
                self.ssh_queue.jump = None;
                false
            }
            Ok(chain) => {
                self.ssh_queue.jump = Some(JumpState {
                    profile_id: id.to_owned(),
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

    /// The resolved chain, for connecting or probing through it. A trusted key store that
    /// cannot be read is an error, so the connection never skips its jump hosts.
    pub(crate) fn jump_host(&self) -> Result<Option<JumpHost>, String> {
        let Some(state) = self
            .ssh_queue
            .jump
            .as_ref()
            .filter(|state| !state.resolved.is_empty())
        else {
            return Ok(None);
        };
        let known = if self.config.ssh.verify_host_keys {
            crate::ssh::load_known_hosts()
                .map_err(|error| crate::ssh::known_hosts_error_text(&error))?
        } else {
            KnownHosts::accept_any()
        };
        let mut chain: Option<JumpHost> = None;
        for hop in &state.resolved {
            let Some(target) = target_of(&hop.profile) else {
                return Err(tr_with(
                    "{name} is not an SSH profile",
                    &[("name", &hop.profile.name)],
                ));
            };
            chain = Some(JumpHost {
                config: SshConfig {
                    target,
                    auth: hop.auth.clone(),
                    cols: 0,
                    rows: 0,
                    forwards: Vec::new(),
                    agent_forward: None,
                    x11: None,
                    prompter: None,
                    command: None,
                    jump: chain.map(Box::new),
                },
                known: known.clone(),
            });
        }
        Ok(chain)
    }

    /// A probe through the chain was refused by its last host: its next credentials are tried.
    /// Returns false when the refusal is final.
    pub(crate) fn retry_jump_login(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let retried = self
            .ssh_queue
            .jump
            .as_mut()
            .is_some_and(JumpState::take_back_refused);
        if retried {
            self.resolve_jump_credentials(window, cx);
        }
        retried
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
        let through = match self.jump_host() {
            Ok(through) => through,
            Err(error) => {
                self.ssh_queue.jump = None;
                return crate::ssh::notice(self, format!("SSH: {error}"), window, cx);
            }
        };
        let prefer = self.trusted_keys();
        let ticket = self.ssh_probes.start();
        cx.spawn_in(window, async move |this, cx| {
            let (host, port) = (target.host.clone(), target.port);
            let probed = cx
                .background_executor()
                .spawn(async move { probe_host_key_via(through.as_ref(), &prefer, &host, port) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.ssh_probes.is_current(ticket) {
                    return;
                }
                match probed {
                    Ok(key) => this.on_jump_fingerprint(&hop, &key, window, cx),
                    // The host before this one refused the agent's keys or a saved password.
                    Err(SshError::AuthFailed) if this.retry_jump_login(window, cx) => {}
                    Err(error) => {
                        this.ssh_queue.jump = None;
                        crate::ssh::notice(
                            this,
                            format!("SSH {}: {}", hop.name, crate::ssh::error_text(&error)),
                            window,
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }

    fn on_jump_fingerprint(
        &mut self,
        hop: &ProfileConfig,
        key: &HostKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = target_of(hop) else {
            return;
        };
        if !self.config.ssh.verify_host_keys {
            return self.resolve_jump_credentials(window, cx);
        }
        let known = match crate::ssh::load_known_hosts() {
            Ok(known) => known,
            Err(error) => {
                self.ssh_queue.jump = None;
                return crate::ssh::notice(self, format!("SSH: {error}"), window, cx);
            }
        };
        match known.status_of(&target.host, target.port, key) {
            HostKeyStatus::Known => {
                crate::ssh::upgrade_known_key(known, &target.host, target.port, key);
                self.resolve_jump_credentials(window, cx);
            }
            // Never offered for trust, like a changed key.
            HostKeyStatus::Revoked => {
                self.ssh_queue.jump = None;
                crate::ssh::notice(
                    self,
                    dt_core::i18n::tr_with(
                        "The key of {host} is REVOKED. Connection refused: {fingerprint}",
                        &[("host", &target.host), ("fingerprint", &key.fingerprint)],
                    ),
                    window,
                    cx,
                );
            }
            HostKeyStatus::Changed => {
                self.ssh_queue.jump = None;
                crate::ssh::notice(
                    self,
                    dt_core::i18n::tr_with(
                        "The key of {host} CHANGED. Connection refused: {fingerprint}",
                        &[("host", &target.host), ("fingerprint", &key.fingerprint)],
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
                        id: crate::ssh::trust_id(JUMP_TRUST, key),
                        title: format!("Trust {}:{} ({})", target.host, target.port, hop.name),
                        detail: Some(format!("{} {}", key.algorithm, key.fingerprint)),
                    },
                ];
                self.open_overlay(PaletteKind::SshTrust, items, String::new(), window, cx);
            }
        }
    }

    /// The answer to a jump host's trust prompt.
    pub(crate) fn on_jump_trust(
        &mut self,
        key: &HostKey,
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
        let trusted = crate::ssh::load_known_hosts()
            .map_err(|error| crate::ssh::known_hosts_error_text(&error))
            .and_then(|mut known| {
                known
                    .trust_key(&target.host, target.port, key)
                    .map_err(|error| crate::ssh::trust_error_text(&error))
            });
        match trusted {
            Ok(()) => self.resolve_jump_credentials(window, cx),
            Err(error) => {
                self.ssh_queue.jump = None;
                crate::ssh::notice(self, format!("SSH: {error}"), window, cx);
            }
        }
    }

    /// The jump host's key file, or its next credentials under [`hop_step`].
    fn resolve_jump_credentials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((hop, tried)) = self
            .ssh_queue
            .jump
            .as_ref()
            .and_then(|state| Some((state.pending.front().cloned()?, state.tried)))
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
                return self.jump_host_ready(auth, None, window, cx);
            }
            self.ssh_queue.jump = None;
            return crate::ssh::notice(
                self,
                dt_core::i18n::tr_with(
                    "SSH {name}: the private key file cannot be read",
                    &[("name", &hop.name)],
                ),
                window,
                cx,
            );
        }
        let source = dt_mod_ssh::agent_source(&self.config.ssh);
        match hop_step(ssh.auth, source.is_some(), tried) {
            HopStep::Agent { fixed } => {
                if let Some(source) = source {
                    let guess = (!fixed).then_some(tried);
                    self.jump_host_ready(SshAuth::Agent { source }, guess, window, cx);
                }
            }
            HopStep::Prompt => self.open_overlay(
                PaletteKind::JumpPassword,
                Vec::new(),
                String::new(),
                window,
                cx,
            ),
            HopStep::Saved => {
                let Some(target) = target_of(&hop) else {
                    return;
                };
                self.load_password(
                    target,
                    window,
                    cx,
                    Box::new(move |this, saved, window, cx| {
                        if let Some(password) = saved {
                            let auth = SshAuth::Password(password);
                            return this.jump_host_ready(auth, Some(tried), window, cx);
                        }
                        // No saved password: the next credentials.
                        if let Some(state) = this.ssh_queue.jump.as_mut() {
                            state.tried.saved = true;
                            this.resolve_jump_credentials(window, cx);
                        }
                    }),
                );
            }
        }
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
            None,
            window,
            cx,
        );
    }

    /// The front host has its credentials; `guess` is what it tried before them, when a
    /// refusal may try others.
    fn jump_host_ready(
        &mut self,
        auth: SshAuth,
        guess: Option<Tried>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.ssh_queue.jump.as_mut()
            && let Some(profile) = state.pending.pop_front()
        {
            state.resolved.push(Resolved {
                profile,
                auth,
                guess,
            });
            state.tried = Tried::default();
        }
        self.next_jump_host(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{HopStep, JumpState, Resolved, Tried, hop_step};
    use dt_config::{ProfileConfig, SshAuth as Method};
    use dt_mod_ssh::SshAuth;
    use zeroize::Zeroizing;

    const NOTHING: Tried = Tried {
        saved: false,
        agent: false,
    };

    #[test]
    fn auto_jump_host_uses_its_saved_password_then_the_agent_then_asks() {
        assert_eq!(hop_step(None, true, NOTHING), HopStep::Saved);
        let no_saved = Tried {
            saved: true,
            agent: false,
        };
        assert_eq!(
            hop_step(None, true, no_saved),
            HopStep::Agent { fixed: false }
        );
        let both = Tried {
            saved: true,
            agent: true,
        };
        assert_eq!(hop_step(None, true, both), HopStep::Prompt);
        assert_eq!(hop_step(None, false, no_saved), HopStep::Prompt);
    }

    #[test]
    fn chosen_jump_methods_are_kept() {
        assert_eq!(
            hop_step(Some(Method::Agent), true, NOTHING),
            HopStep::Agent { fixed: true }
        );
        assert_eq!(
            hop_step(Some(Method::Agent), false, NOTHING),
            HopStep::Saved
        );
        let no_saved = Tried {
            saved: true,
            agent: false,
        };
        assert_eq!(
            hop_step(Some(Method::Password), true, no_saved),
            HopStep::Prompt
        );
    }

    fn hop(name: &str) -> ProfileConfig {
        ProfileConfig {
            name: name.to_owned(),
            ..ProfileConfig::default()
        }
    }

    #[test]
    fn a_refused_agent_login_takes_the_host_back_to_ask_a_password() {
        let mut state = JumpState::default();
        state.resolved.push(Resolved {
            profile: hop("bastion"),
            auth: SshAuth::Agent {
                source: dt_mod_ssh::AgentSource::Socket("/agent".into()),
            },
            guess: Some(Tried {
                saved: true,
                agent: false,
            }),
        });
        assert!(state.take_back_refused());
        assert_eq!(
            state.pending.front().map(|p| p.name.as_str()),
            Some("bastion")
        );
        assert_eq!(
            hop_step(None, true, state.tried),
            HopStep::Prompt,
            "the agent was refused and there is no saved password"
        );
    }

    #[test]
    fn a_refused_saved_password_tries_the_agent_and_a_typed_one_is_final() {
        let mut state = JumpState::default();
        state.resolved.push(Resolved {
            profile: hop("bastion"),
            auth: SshAuth::Password(Zeroizing::new("old".to_owned())),
            guess: Some(NOTHING),
        });
        assert!(state.take_back_refused());
        assert_eq!(
            hop_step(None, true, state.tried),
            HopStep::Agent { fixed: false }
        );
        state.pending.clear();
        state.resolved.push(Resolved {
            profile: hop("bastion"),
            auth: SshAuth::Password(Zeroizing::new("typed".to_owned())),
            guess: None,
        });
        assert!(!state.take_back_refused());
        assert_eq!(state.resolved.len(), 1);
    }
}
