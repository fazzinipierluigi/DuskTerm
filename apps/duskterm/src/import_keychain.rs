//! Keychain access for the Tabby import. It runs through a headless GPUI app, so it shares the
//! keychain code the app already ships instead of compiling a second copy (1.3 MB).

use dt_mod_tabby_import::KeychainLookup;
use gpui::{Application, AsyncApp};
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

/// Reads Tabby's keychain entries for `lookups`. Only reads: Tabby's entries never change, and
/// the values found are never printed or logged.
pub(crate) async fn read_tabby_keychain(
    lookups: Vec<KeychainLookup>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Vec<(KeychainLookup, Zeroizing<String>)>> {
    let mut found = Vec::new();
    for lookup in lookups {
        for service in &lookup.services {
            let attributes = vec![
                ("service".to_owned(), service.clone()),
                ("account".to_owned(), lookup.account.clone()),
            ];
            let read = cx.update(|cx| cx.read_secret_by_attributes(attributes))?;
            if let Some(secret) = read.await? {
                let text = Zeroizing::new(String::from_utf8(secret)?);
                found.push((lookup.clone(), text));
                break;
            }
        }
    }
    Ok(found)
}

/// The app's keychain entry for a password found in Tabby's.
pub(crate) fn ssh_write(lookup: &KeychainLookup, secret: &Zeroizing<String>) -> KeychainWrite {
    KeychainWrite {
        url: format!("ssh://{}@{}:{}", lookup.account, lookup.host, lookup.port),
        user: lookup.account.clone(),
        secret: secret.clone(),
    }
}

/// Stores `writes` under the app's keychain entries. Existing entries are never replaced.
/// Returns (stored, kept).
pub(crate) async fn write_keychain(
    writes: Vec<KeychainWrite>,
    cx: &mut AsyncApp,
) -> anyhow::Result<(usize, usize)> {
    let (mut stored, mut kept) = (0, 0);
    for write in writes {
        let existing = cx.update(|cx| cx.read_credentials(&write.url))?.await?;
        if existing.is_some() {
            kept += 1;
            continue;
        }
        cx.update(|cx| cx.write_credentials(&write.url, &write.user, write.secret.as_bytes()))?
            .await?;
        stored += 1;
    }
    Ok((stored, kept))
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
                let found = read_tabby_keychain(lookups, cx).await?;
                let copies = found
                    .iter()
                    .filter(|_| store_found)
                    .map(|(lookup, secret)| ssh_write(lookup, secret));
                let writes: Vec<KeychainWrite> = copies.chain(writes).collect();
                let (stored, kept) = write_keychain(writes, cx).await?;
                anyhow::Ok(KeychainOutcome {
                    found,
                    stored,
                    kept,
                })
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
