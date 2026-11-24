//! Reads Tabby's SSH passwords from the Linux keychain and stores them under DuskTerm's entry,
//! the one GPUI's credentials API reads. Tabby's entries are never changed.

use anyhow::Context as _;
use futures::executor::block_on;
use zeroize::Zeroizing;

/// Label of DuskTerm's keychain items, as GPUI writes them.
const LABEL: &str = "DuskTerm";

/// Finds a keytar password: service `services[i]`, account `account`.
pub(crate) fn read_tabby(
    services: &[String],
    account: &str,
) -> anyhow::Result<Option<Zeroizing<String>>> {
    block_on(async {
        let keyring = oo7::Keyring::new().await?;
        keyring.unlock().await?;
        for service in services {
            let attributes = vec![("service", service.as_str()), ("account", account)];
            let items = keyring.search_items(&attributes).await?;
            if let Some(item) = items.first() {
                item.unlock().await?;
                let secret = item.secret().await?;
                let text =
                    String::from_utf8(secret.to_vec()).context("the password is not text")?;
                return Ok(Some(Zeroizing::new(text)));
            }
        }
        Ok(None)
    })
}

/// Stores a password for DuskTerm unless one is already there. Returns whether it was stored.
pub(crate) fn store_duskterm(url: &str, user: &str, password: &str) -> anyhow::Result<bool> {
    block_on(async {
        let keyring = oo7::Keyring::new().await?;
        keyring.unlock().await?;
        let attributes = vec![("url", url), ("username", user)];
        for item in keyring.search_items(&vec![("url", url)]).await? {
            if item.label().await.is_ok_and(|label| label == LABEL) {
                return Ok(false);
            }
        }
        keyring
            .create_item(LABEL, &attributes, password.as_bytes().to_vec(), false)
            .await?;
        Ok(true)
    })
}
