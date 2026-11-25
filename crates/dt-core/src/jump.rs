//! Jump host chains, as Tabby's `jumpHost`: a profile reached through another SSH profile,
//! which may itself go through another.

use dt_config::{Config, ProfileConfig};

/// Why a chain cannot be used.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum JumpError {
    #[error("the jump host chain of {0} loops back on itself")]
    Loop(String),
    #[error("the jump host {0} no longer exists")]
    Missing(String),
    #[error("the jump host {0} is not an SSH profile")]
    NotSsh(String),
}

/// The jump hosts of profile `id`, from the first one to connect to the one just before it.
///
/// # Errors
/// When a jump host is missing, is not SSH, or the chain loops.
pub fn jump_chain(config: &Config, id: &str) -> Result<Vec<ProfileConfig>, JumpError> {
    let mut seen = vec![id.to_owned()];
    let mut chain = Vec::new();
    let mut next = config
        .profiles
        .iter()
        .find(|p| p.id == id)
        .and_then(|p| p.ssh.as_ref())
        .and_then(|ssh| ssh.jump_host.clone());
    while let Some(hop) = next.take() {
        if seen.contains(&hop) {
            return Err(JumpError::Loop(id.to_owned()));
        }
        let profile = config
            .profiles
            .iter()
            .find(|p| p.id == hop)
            .ok_or_else(|| JumpError::Missing(hop.clone()))?;
        let ssh = profile
            .ssh
            .as_ref()
            .ok_or_else(|| JumpError::NotSsh(hop.clone()))?;
        next.clone_from(&ssh.jump_host);
        seen.push(hop);
        chain.push(profile.clone());
    }
    chain.reverse();
    Ok(chain)
}
