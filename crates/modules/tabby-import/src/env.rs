//! Environment variables of Tabby local profiles. Tabby keeps them in its config. Values whose
//! names look secret are moved to the secret store instead, and the profile keeps a reference.

use zeroize::Zeroizing;

pub use dt_core::profiles::{env_reference, env_secret_key};

/// Words that mark a variable as secret when they form a whole part of its name.
const SECRET_WORDS: [&str; 10] = [
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "PASS",
    "KEY",
    "APIKEY",
    "AUTH",
    "CREDENTIAL",
    "CREDENTIALS",
];

/// Endings that mark a joined name as secret, such as `SSHPASS`.
const SECRET_ENDINGS: [&str; 4] = ["PASS", "PASSWORD", "TOKEN", "SECRET"];

/// Whether a variable name looks like it holds a secret.
#[must_use]
pub fn is_secret_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.split(['_', '-', '.']).any(|part| {
        SECRET_WORDS.contains(&part) || SECRET_ENDINGS.iter().any(|end| part.ends_with(end))
    })
}

/// A secret variable to store. Its value never appears in `Debug` output.
#[derive(Clone, Eq, PartialEq)]
pub struct EnvSecret {
    pub profile_id: String,
    pub name: String,
    value: Zeroizing<String>,
}

impl EnvSecret {
    pub(crate) fn new(profile_id: &str, name: &str, value: &str) -> Self {
        Self {
            profile_id: profile_id.to_owned(),
            name: name.to_owned(),
            value: Zeroizing::new(value.to_owned()),
        }
    }

    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Secret store entry: `env/<profile>/<NAME>`.
    #[must_use]
    pub fn key(&self) -> String {
        format!("env/{}/{}", self.profile_id, self.name)
    }
}

impl std::fmt::Debug for EnvSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EnvSecret")
            .field("profile_id", &self.profile_id)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}
