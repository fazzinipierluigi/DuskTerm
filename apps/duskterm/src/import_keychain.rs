//! Keychain access for the Tabby import. It runs through a headless GPUI app, so it shares the
//! keychain code the app already ships instead of compiling a second copy (1.3 MB).

use dt_mod_tabby_import::KeychainLookup;
use gpui::Application;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

/// A password to store under the app's keychain entry.
pub(crate) struct KeychainWrite {
    pub url: String,
    pub user: String,
    pub secret: Zeroizing<String>,
}

/// What one keychain session found and stored.
#[derive(Default)]
pub(crate) struct KeychainOutcome {
    /// Tabby passwords found, in lookup order.
    pub found: Vec<(KeychainLookup, Zeroizing<String>)>,
    pub stored: usize,
    pub kept: usize,
}

/// Reads Tabby's keychain entries for `lookups`, then stores `writes`, and the found passwords
/// too when `store_found` is set. Existing entries are never replaced. Tabby's are never changed.
pub(crate) fn session(
    lookups: Vec<KeychainLookup>,
    writes: Vec<KeychainWrite>,
    store_found: bool,
) -> anyhow::Result<KeychainOutcome> {
    let slot: Arc<Mutex<Option<anyhow::Result<KeychainOutcome>>>> = Arc::new(Mutex::new(None));
    let out = slot.clone();
    Application::headless().run(move |cx| {
        cx.spawn(async move |cx| {
            let result = async {
                let mut outcome = KeychainOutcome::default();
                for lookup in lookups {
                    for service in &lookup.services {
                        let attributes = vec![
                            ("service".to_owned(), service.clone()),
                            ("account".to_owned(), lookup.account.clone()),
                        ];
                        let read = cx.update(|cx| cx.read_secret_by_attributes(attributes))?;
                        if let Some(secret) = read.await? {
                            let text = Zeroizing::new(String::from_utf8(secret)?);
                            outcome.found.push((lookup.clone(), text));
                            break;
                        }
                    }
                }
                let found = outcome
                    .found
                    .iter()
                    .filter(|_| store_found)
                    .map(|(lookup, secret)| KeychainWrite {
                        url: format!("ssh://{}@{}:{}", lookup.account, lookup.host, lookup.port),
                        user: lookup.account.clone(),
                        secret: secret.clone(),
                    });
                let writes: Vec<KeychainWrite> = found.chain(writes).collect();
                for write in writes {
                    let existing = cx.update(|cx| cx.read_credentials(&write.url))?.await?;
                    if existing.is_some() {
                        outcome.kept += 1;
                        continue;
                    }
                    cx.update(|cx| {
                        cx.write_credentials(&write.url, &write.user, write.secret.as_bytes())
                    })?
                    .await?;
                    outcome.stored += 1;
                }
                anyhow::Ok(outcome)
            }
            .await;
            if let Ok(mut out) = out.lock() {
                *out = Some(result);
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
    slot.lock()
        .ok()
        .and_then(|mut slot| slot.take())
        .unwrap_or_else(|| Err(anyhow::anyhow!("the keychain session did not finish")))
}
