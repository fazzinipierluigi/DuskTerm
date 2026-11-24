//! Environment variables of Tabby local profiles. Tabby keeps them in its config. Values whose
//! names look secret are moved to the secret store instead, and the profile keeps a reference.

use zeroize::Zeroizing;

pub use dt_core::profiles::{env_reference, env_secret_key, script_reference};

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

/// Words in a login script's `expect` that mean its `send` text is a secret.
const PROMPT_WORDS: [&str; 14] = [
    // "assword" also catches regular expressions such as `[Pp]assword`.
    "assword",
    "pass",
    "pin",
    "secret",
    "token",
    "otp",
    "code",
    "key",
    "contraseña",
    "senha",
    "пароль",
    "密码",
    "パスワード",
    "암호",
];

/// Whether a login script answers a password-like prompt.
#[must_use]
pub fn is_secret_prompt(expect: &str) -> bool {
    let lower = expect.to_lowercase();
    PROMPT_WORDS.iter().any(|word| lower.contains(word))
}

/// A secret to store: an environment value or a login script answer. Its value never appears
/// in `Debug` output.
#[derive(Clone, Eq, PartialEq)]
pub struct ImportSecret {
    pub profile_id: String,
    /// The variable name, or `login script N`.
    pub name: String,
    key: String,
    value: Zeroizing<String>,
}

impl ImportSecret {
    pub(crate) fn env(profile_id: &str, name: &str, value: &str) -> Self {
        Self {
            profile_id: profile_id.to_owned(),
            name: name.to_owned(),
            key: format!("env/{profile_id}/{name}"),
            value: Zeroizing::new(value.to_owned()),
        }
    }

    pub(crate) fn script(profile_id: &str, index: usize, value: &str) -> Self {
        Self {
            profile_id: profile_id.to_owned(),
            name: format!("login script {}", index + 1),
            key: format!("script/{profile_id}/{index}"),
            value: Zeroizing::new(value.to_owned()),
        }
    }

    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Secret store entry, `env/<profile>/<NAME>` or `script/<profile>/<index>`.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl std::fmt::Debug for ImportSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImportSecret")
            .field("profile_id", &self.profile_id)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}
