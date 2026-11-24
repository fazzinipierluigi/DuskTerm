//! Tabby keeps SSH passwords in the system keychain through keytar when its vault is off.
//! The service is `ssh@host`, with `:port` when the profile sets a port, and the account is
//! the user. These lookups are only read, never changed.

use dt_config::Config;

/// Where an imported SSH profile's password may be in Tabby's keychain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeychainLookup {
    /// keytar services to try, most specific first.
    pub services: Vec<String>,
    pub account: String,
    pub host: String,
    pub port: u16,
}

/// One lookup per SSH profile that came from Tabby.
#[must_use]
pub fn keychain_lookups(config: &Config) -> Vec<KeychainLookup> {
    config
        .profiles
        .iter()
        .filter(|profile| profile.id.starts_with("tabby:"))
        .filter_map(|profile| profile.ssh.as_ref())
        .map(|ssh| KeychainLookup {
            services: vec![
                format!("ssh@{}:{}", ssh.host, ssh.port),
                format!("ssh@{}", ssh.host),
            ],
            account: ssh.user.clone(),
            host: ssh.host.clone(),
            port: ssh.port,
        })
        .collect()
}
