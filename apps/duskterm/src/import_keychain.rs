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
    /// The write that stopped the session; the counts are what was done before it.
    pub write_error: Option<anyhow::Error>,
}

/// What a read of Tabby's keychain entries found, and the error that stopped it, if any.
pub(crate) struct KeychainRead {
    pub found: Vec<(KeychainLookup, Zeroizing<String>)>,
    pub error: Option<anyhow::Error>,
}

/// How far a copy into the keychain got: the counts are what was done before `error`.
#[derive(Debug, Default)]
pub(crate) struct KeychainProgress {
    pub stored: usize,
    pub kept: usize,
    pub error: Option<anyhow::Error>,
}

/// Reads each lookup's services through `read`, most specific first. A failure stops the read
/// and keeps what was found before it. Values are never printed or logged.
pub(crate) async fn read_each<F, Fut>(lookups: Vec<KeychainLookup>, mut read: F) -> KeychainRead
where
    F: FnMut(Vec<(String, String)>) -> Fut,
    Fut: Future<Output = anyhow::Result<Option<Vec<u8>>>>,
{
    let mut found = Vec::new();
    for lookup in lookups {
        for service in &lookup.services {
            let attributes = vec![
                ("service".to_owned(), service.clone()),
                ("account".to_owned(), lookup.account.clone()),
            ];
            match read(attributes).await {
                Ok(Some(bytes)) => {
                    let bytes = Zeroizing::new(bytes);
                    match std::str::from_utf8(&bytes) {
                        Ok(text) => found.push((lookup.clone(), Zeroizing::new(text.to_owned()))),
                        Err(error) => {
                            return KeychainRead {
                                found,
                                error: Some(error.into()),
                            };
                        }
                    }
                    break;
                }
                Ok(None) => {}
                Err(error) => {
                    return KeychainRead {
                        found,
                        error: Some(error),
                    };
                }
            }
        }
    }
    KeychainRead { found, error: None }
}

/// Stores each write through `store`, which gives `true` when it stored and `false` when an
/// entry was already there and kept. A failure stops the copy with the counts so far.
pub(crate) async fn write_each<F, Fut>(writes: Vec<KeychainWrite>, mut store: F) -> KeychainProgress
where
    F: FnMut(KeychainWrite) -> Fut,
    Fut: Future<Output = anyhow::Result<bool>>,
{
    let mut progress = KeychainProgress::default();
    for write in writes {
        match store(write).await {
            Ok(true) => progress.stored += 1,
            Ok(false) => progress.kept += 1,
            Err(error) => {
                progress.error = Some(error);
                break;
            }
        }
    }
    progress
}

/// Reads Tabby's keychain entries for `lookups`. Only reads: Tabby's entries never change.
pub(crate) async fn read_tabby_keychain(
    lookups: Vec<KeychainLookup>,
    cx: &mut AsyncApp,
) -> KeychainRead {
    let cx = cx.clone();
    read_each(lookups, move |attributes| {
        let cx = cx.clone();
        async move {
            cx.update(|cx| cx.read_secret_by_attributes(attributes))?
                .await
        }
    })
    .await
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
pub(crate) async fn write_keychain(
    writes: Vec<KeychainWrite>,
    cx: &mut AsyncApp,
) -> KeychainProgress {
    let cx = cx.clone();
    write_each(writes, move |write| {
        let cx = cx.clone();
        async move {
            if cx
                .update(|cx| cx.read_credentials(&write.url))?
                .await?
                .is_some()
            {
                return Ok(false);
            }
            cx.update(|cx| cx.write_credentials(&write.url, &write.user, write.secret.as_bytes()))?
                .await?;
            Ok(true)
        }
    })
    .await
}

/// Reads Tabby's keychain entries for `lookups`, then stores `writes`, and the found passwords
/// too when `store_found` is set. Existing entries are never replaced. Tabby's are never changed.
/// A failed read stores nothing; a failed write is in the outcome, after what was stored.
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
                let read = read_tabby_keychain(lookups, cx).await;
                if let Some(error) = read.error {
                    return Err(error);
                }
                let found = read.found;
                let copies = found
                    .iter()
                    .filter(|_| store_found)
                    .map(|(lookup, secret)| ssh_write(lookup, secret));
                let writes: Vec<KeychainWrite> = copies.chain(writes).collect();
                let progress = write_keychain(writes, cx).await;
                anyhow::Ok(KeychainOutcome {
                    found,
                    stored: progress.stored,
                    kept: progress.kept,
                    write_error: progress.error,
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{KeychainWrite, read_each, write_each};
    use dt_mod_tabby_import::KeychainLookup;
    use zeroize::Zeroizing;

    fn write(n: usize) -> KeychainWrite {
        KeychainWrite {
            url: format!("ssh://u@h{n}:22"),
            user: "u".to_owned(),
            secret: Zeroizing::new("test value".to_owned()),
        }
    }

    fn lookup(host: &str) -> KeychainLookup {
        KeychainLookup {
            services: vec![format!("ssh@{host}:22"), format!("ssh@{host}")],
            account: "u".to_owned(),
            host: host.to_owned(),
            port: 22,
        }
    }

    #[test]
    fn a_failing_store_keeps_the_counts_so_far() {
        let mut calls = 0;
        let progress =
            futures::executor::block_on(write_each((0..5).map(write).collect(), |write| {
                calls += 1;
                let n = calls;
                async move {
                    match n {
                        1 | 3 => Ok(true),
                        2 => Ok(false),
                        _ => Err(anyhow::anyhow!("locked {}", write.url)),
                    }
                }
            }));
        assert_eq!((progress.stored, progress.kept, calls), (2, 1, 4));
        assert!(progress.error.unwrap().to_string().contains("h3"));
    }

    #[test]
    fn a_failing_read_keeps_what_was_found() {
        let read = futures::executor::block_on(read_each(
            vec![lookup("a"), lookup("b"), lookup("c")],
            |attributes| async move {
                let service = &attributes[0].1;
                match service.as_str() {
                    // "a" is found under its second service.
                    "ssh@a" => Ok(Some(b"test value".to_vec())),
                    "ssh@b:22" => Err(anyhow::anyhow!("keychain locked")),
                    _ => Ok(None),
                }
            },
        ));
        assert_eq!(read.found.len(), 1);
        assert_eq!(read.found[0].0.host, "a");
        assert!(read.error.is_some());
    }
}
