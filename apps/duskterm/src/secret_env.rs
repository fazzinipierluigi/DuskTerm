//! Profile environments: `$NAME` expansion as Tabby, and values kept in the secret store
//! (the vault when it exists, else the system keychain), read when the profile opens.

use crate::pane::{PaneOptions, TerminalPane, local_connector};
use crate::workspace::Workspace;
use dt_core::profiles::{env_secret_key, substitute_env};
use gpui::{Context, Entity, Window};
use std::collections::HashMap;
use zeroize::Zeroizing;

/// Receives the resolved environment.
pub(crate) type EnvDone =
    Box<dyn FnOnce(&mut Workspace, Vec<(String, String)>, &mut Window, &mut Context<Workspace>)>;

/// Receives secret store entries by key.
pub(crate) type SecretsDone = Box<
    dyn FnOnce(
        &mut Workspace,
        HashMap<String, Zeroizing<String>>,
        &mut Window,
        &mut Context<Workspace>,
    ),
>;

/// Keychain entry of a secret value.
#[must_use]
pub(crate) fn keychain_url(key: &str) -> String {
    format!("secret://{key}")
}

/// Expands plain values. Secret references are left for [`Workspace::resolve_env`].
#[must_use]
pub(crate) fn expand_plain(env: Vec<(String, String)>) -> Vec<(String, String)> {
    env.into_iter()
        .map(|(name, value)| {
            if env_secret_key(&value).is_some() {
                (name, value)
            } else {
                let value = substitute_env(&value, cfg!(windows), |name| std::env::var(name).ok());
                (name, value)
            }
        })
        .collect()
}

/// Whether an environment holds secret references.
#[must_use]
pub(crate) fn has_secrets(env: &[(String, String)]) -> bool {
    env.iter().any(|(_, value)| env_secret_key(value).is_some())
}

fn apply(
    env: Vec<(String, String)>,
    secrets: &HashMap<String, Zeroizing<String>>,
) -> Vec<(String, String)> {
    env.into_iter()
        .map(|(name, value)| match env_secret_key(&value) {
            // A value that cannot be read becomes empty, as Tabby treats unknown variables.
            Some(key) => {
                let secret = secrets
                    .get(key)
                    .map_or_else(String::new, |secret| secret.to_string());
                (name, secret)
            }
            None => (name, value),
        })
        .collect()
}

impl Workspace {
    /// Reads secret store entries, from the vault when it exists (unlocking it if needed), else
    /// from the system keychain. Entries that cannot be read are missing from the map.
    pub(crate) fn resolve_secrets(
        &mut self,
        keys: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: SecretsDone,
    ) {
        if keys.is_empty() {
            return done(self, HashMap::new(), window, cx);
        }
        #[cfg(feature = "vault")]
        if self.vault.exists() {
            return self.with_vault(
                Box::new(move |this, open, window, cx| {
                    let secrets: HashMap<String, Zeroizing<String>> = keys
                        .iter()
                        .filter_map(|key| {
                            let vault = this.vault.unlocked.as_ref().filter(|_| open)?;
                            Some((key.clone(), Zeroizing::new(vault.get(key)?.to_owned())))
                        })
                        .collect();
                    done(this, secrets, window, cx);
                }),
                window,
                cx,
            );
        }
        let reads: Vec<_> = keys
            .into_iter()
            .map(|key| {
                let read = cx.read_credentials(&keychain_url(&key));
                (key, read)
            })
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let mut secrets = HashMap::new();
            for (key, read) in reads {
                if let Ok(Some((_, secret))) = read.await
                    && let Ok(text) = String::from_utf8(secret)
                {
                    secrets.insert(key, Zeroizing::new(text));
                }
            }
            let _ = this.update_in(cx, |this, window, cx| done(this, secrets, window, cx));
        })
        .detach();
    }

    /// Stores a secret under `key`: in the vault when one exists (unlocking it if needed), else
    /// in the system keychain.
    #[cfg(any(feature = "ai", feature = "sync", feature = "tabby-import"))]
    pub(crate) fn store_secret(
        &mut self,
        key: String,
        value: Zeroizing<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "vault")]
        if self.vault.exists() {
            return self.with_vault(
                Box::new(move |this, open, window, cx| {
                    if open {
                        this.vault_update(window, cx, |vault| vault.set(&key, &value));
                    }
                }),
                window,
                cx,
            );
        }
        let _ = window;
        let write = cx.write_credentials(&keychain_url(&key), "duskterm", value.as_bytes());
        cx.spawn(async move |_, _| {
            if let Err(error) = write.await {
                tracing::warn!(%error, "could not save a secret in the keychain");
            }
        })
        .detach();
    }

    /// Reads the secret values of `env`, unlocking the vault if needed, then calls `done`.
    pub(crate) fn resolve_env(
        &mut self,
        env: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: EnvDone,
    ) {
        let keys: Vec<String> = env
            .iter()
            .filter_map(|(_, value)| env_secret_key(value).map(str::to_owned))
            .collect();
        self.resolve_secrets(
            keys,
            window,
            cx,
            Box::new(move |this, secrets, window, cx| done(this, apply(env, &secrets), window, cx)),
        );
    }

    /// Starts a local profile whose environment holds secrets in `pane`, once they are read.
    pub(crate) fn start_with_secrets(
        &mut self,
        mut options: PaneOptions,
        pane: &Entity<TerminalPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = pane.downgrade();
        let env = std::mem::take(&mut options.env);
        options.settings = self.pane_settings();
        self.resolve_env(
            env,
            window,
            cx,
            Box::new(move |_, env, _, cx| {
                options.env = env;
                if let Some(pane) = pane.upgrade() {
                    let connector = local_connector(&options);
                    pane.update(cx, |pane, cx| pane.connect(connector, cx));
                }
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_resolve_and_missing_ones_become_empty() {
        let env = vec![
            ("A".to_owned(), "secret:env/p/A".to_owned()),
            ("B".to_owned(), "secret:env/p/B".to_owned()),
            ("C".to_owned(), "plain".to_owned()),
        ];
        let secrets = HashMap::from([("env/p/A".to_owned(), Zeroizing::new("s3".to_owned()))]);
        assert_eq!(
            apply(env, &secrets),
            [
                ("A".to_owned(), "s3".to_owned()),
                ("B".to_owned(), String::new()),
                ("C".to_owned(), "plain".to_owned()),
            ]
        );
    }

    #[test]
    fn plain_values_expand_and_references_wait() {
        // Windows profiles write variables as `%NAME%`, the others as `$NAME`.
        let unset = if cfg!(windows) {
            "%DUSKTERM_SURELY_UNSET_VAR%!"
        } else {
            "$DUSKTERM_SURELY_UNSET_VAR!"
        };
        let env = vec![
            ("REF".to_owned(), "secret:env/p/REF".to_owned()),
            ("UNKNOWN".to_owned(), unset.to_owned()),
        ];
        let expanded = expand_plain(env);
        assert_eq!(expanded[0].1, "secret:env/p/REF");
        assert_eq!(expanded[1].1, "!");
        assert!(has_secrets(&expanded));
    }
}
