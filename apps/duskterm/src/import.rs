//! `duskterm --import-tabby`: preview by default, and never writes to Tabby's files.

use crate::vault::read_secret;
use anyhow::{Context as _, bail};
use dt_config::{ConfigStore, config_dir};
use dt_mod_tabby_import::{
    ImportError, ImportSecret, KeychainLookup, MoveReport, Report, StoredVault, TabbyVault,
    decrypt_vault, keychain_lookups, move_secrets, plan_import,
};
use dt_secrets::{KdfParams, Vault};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Help text for the import options.
pub const USAGE: &str = "      --import-tabby [PATH] [--apply] [--vault]\n                     Preview an import of a Tabby config. --apply writes it, --vault also moves its secrets";

struct Options {
    path: Option<PathBuf>,
    apply: bool,
    vault: bool,
}

fn parse(args: &[String]) -> anyhow::Result<Options> {
    let mut options = Options {
        path: None,
        apply: false,
        vault: false,
    };
    for arg in args {
        match arg.as_str() {
            "--apply" => options.apply = true,
            "--vault" => options.vault = true,
            flag if flag.starts_with("--") => bail!("unknown import option: {flag}"),
            path if options.path.is_none() => options.path = Some(PathBuf::from(path)),
            extra => bail!("unexpected argument: {extra}"),
        }
    }
    Ok(options)
}

pub(crate) fn candidates() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = var("TABBY_CONFIG_DIRECTORY").into_iter().collect();
    dirs.extend(var("APPDATA").map(|dir| dir.join("tabby")));
    dirs.extend(var("XDG_CONFIG_HOME").map(|dir| dir.join("tabby")));
    if let Some(home) = var("HOME").or_else(|| var("USERPROFILE")) {
        dirs.push(home.join(".config/tabby"));
        dirs.push(home.join("Library/Application Support/tabby"));
    }
    dirs.into_iter()
        .map(|dir| dir.join("config.yaml"))
        .collect()
}

fn print_section(title: &str, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    println!("{title} ({}):", lines.len());
    for line in lines {
        // Names come from a file, so they must not drive the terminal.
        let shown: String = line
            .chars()
            .map(|c| if c.is_control() { '?' } else { c })
            .collect();
        println!("  {shown}");
    }
}

fn print_report(report: &Report) {
    print_section("Imported", &report.imported);
    print_section("Adapted", &report.adapted);
    print_section("Skipped", &report.skipped);
}

fn open_target_vault(path: &Path) -> anyhow::Result<Vault> {
    if path.exists() {
        let passphrase = read_secret("DuskTerm vault passphrase: ")?;
        return Vault::open(path, &passphrase).context("could not open the DuskTerm vault");
    }
    let passphrase = read_secret("New DuskTerm vault passphrase: ")?;
    let repeated = read_secret("Repeat the passphrase: ")?;
    if passphrase.is_empty() || *passphrase != *repeated {
        bail!("the passphrases are empty or do not match");
    }
    Vault::create(path, &passphrase, KdfParams::DEFAULT)
        .context("could not create the DuskTerm vault")
}

fn backup(config: &Path) -> anyhow::Result<()> {
    if let Some(target) = backup_config(config)? {
        println!("Backup: {}", target.display());
    }
    Ok(())
}

/// Copies the `DuskTerm` config next to itself before an import changes it. `None` when there is
/// no config yet.
pub(crate) fn backup_config(config: &Path) -> anyhow::Result<Option<PathBuf>> {
    if !config.exists() {
        return Ok(None);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let target = config.with_extension(format!("toml.pre-tabby-import-{stamp}.bak"));
    let bytes = fs::read(config)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(Some(target))
}

fn execute(options: Options) -> anyhow::Result<()> {
    let source = options
        .path
        .or_else(|| candidates().into_iter().find(|path| path.is_file()))
        .context("no Tabby config found, pass its path")?;
    let text = fs::read_to_string(&source)
        .with_context(|| format!("could not read {}", source.display()))?;
    let dir = config_dir();
    let (mut store, _) = ConfigStore::open(&dir)?;
    if let Some(reason) = store.protected_reason() {
        bail!("the DuskTerm config cannot be changed because {reason}");
    }
    let plan = plan_import(&text, store.config())?;
    print_report(&plan.report);
    if plan
        .report
        .imported
        .iter()
        .any(|line| line.contains("(local): runs"))
    {
        println!("Check the commands above. A profile runs its command when you open it.");
    }
    if options.apply && options.vault && plan.vault_invalid {
        bail!("the Tabby vault is damaged, nothing was imported");
    }
    if !options.apply {
        println!("Preview only. Nothing was written. Add --apply to import.");
        println!("SSH passwords Tabby saved in the system keychain are copied with --apply.");
        return Ok(());
    }
    // The passphrase is checked before the DuskTerm vault is opened or created, so a wrong one
    // leaves nothing behind.
    let secrets: Option<(&StoredVault, Zeroizing<String>)> = match (&plan.vault, options.vault) {
        (Some(stored), true) => {
            let passphrase = read_secret("Tabby vault passphrase: ")?;
            decrypt_vault(stored, &passphrase)?;
            Some((stored, passphrase))
        }
        (Some(_), false) => {
            println!("The Tabby vault was left out. Add --vault to move its secrets.");
            None
        }
        (None, _) => None,
    };
    // Secrets are stored first, so a failure leaves the configuration untouched.
    let vault_path = dir.join("vault.bin");
    let mut target = None;
    if let Some((stored, passphrase)) = secrets {
        let mut vault = open_target_vault(&vault_path)?;
        let moved = import_tabby_vault(stored, &passphrase, &mut vault)?;
        drop(passphrase);
        vault.save().context("could not save the DuskTerm vault")?;
        println!(
            "Secrets moved to the encrypted vault: {}. Already present and kept: {}",
            moved.moved, moved.kept
        );
        target = Some(vault);
    }
    store_secrets(&plan.config, &plan.report.secrets, &vault_path, &mut target)?;
    backup(&store.path())?;
    *store.config_mut() = plan.config;
    store.save()?;
    #[cfg(feature = "ssh")]
    {
        let (added, conflicts) = trust_known_hosts(&plan.known_hosts);
        if added + conflicts > 0 {
            println!(
                "Trusted host keys added: {added}. Hosts already known with another key: {conflicts}"
            );
        }
    }
    println!("Import complete. Tabby's files were not changed.");
    Ok(())
}

/// Trusts the server keys Tabby trusted: new hosts are added; a host `DuskTerm` knows with
/// another key is left alone, so an import never replaces a key. Returns (added, conflicting).
#[cfg(feature = "ssh")]
pub(crate) fn trust_known_hosts(hosts: &[dt_mod_tabby_import::KnownHost]) -> (usize, usize) {
    let Ok(mut known) = crate::ssh::load_known_hosts() else {
        return (0, 0);
    };
    merge_known_hosts(&mut known, hosts)
}

/// Adds Tabby's keys to `known`, each with its algorithm when Tabby gives one, so a host with
/// keys of several algorithms keeps them all.
#[cfg(feature = "ssh")]
fn merge_known_hosts(
    known: &mut dt_mod_ssh::KnownHosts,
    hosts: &[dt_mod_tabby_import::KnownHost],
) -> (usize, usize) {
    use dt_mod_ssh::{HostKey, HostKeyStatus};
    let (mut added, mut conflicts) = (0, 0);
    for host in hosts {
        let key = host.algorithm.as_ref().map(|algorithm| HostKey {
            algorithm: algorithm.clone(),
            fingerprint: host.fingerprint.clone(),
            // Tabby keeps only fingerprints: the line becomes a full OpenSSH line on the first
            // connection whose key matches.
            public_key: None,
        });
        let status = match &key {
            Some(key) => known.status_of(&host.host, host.port, key),
            None => known.status(&host.host, host.port, &host.fingerprint),
        };
        match status {
            HostKeyStatus::Known => {}
            HostKeyStatus::Changed | HostKeyStatus::Revoked => conflicts += 1,
            HostKeyStatus::Unknown => {
                let trusted = match &key {
                    Some(key) => known.trust_key(&host.host, host.port, key),
                    None => known.trust(&host.host, host.port, &host.fingerprint),
                };
                if trusted.is_ok() {
                    added += 1;
                }
            }
        }
    }
    (added, conflicts)
}

/// Moves the secrets of Tabby's vault into `target`, which the caller saves. A wrong passphrase
/// is [`ImportError::VaultDecrypt`] and moves nothing. Entries already in `target` are kept.
pub(crate) fn import_tabby_vault(
    stored: &StoredVault,
    passphrase: &str,
    target: &mut Vault,
) -> Result<MoveReport, ImportError> {
    let secrets: TabbyVault = decrypt_vault(stored, passphrase)?;
    Ok(move_secrets(&secrets, target))
}

/// Copies the SSH passwords Tabby kept in the system keychain into `target`, which the caller
/// saves. It runs its own headless keychain session, so it is for the command line; the app
/// reads the keychain through its own context and then calls [`store_keychain_passwords`].
/// A keychain that cannot be read moves nothing and says so.
pub(crate) fn import_keychain(config: &dt_config::Config, target: &mut Vault) -> MoveReport {
    let lookups = keychain_lookups(config);
    if lookups.is_empty() {
        return MoveReport::default();
    }
    match crate::import_keychain::session(lookups, Vec::new(), false) {
        // Nothing is written to the keychain here, so there is no write error to report.
        Ok(outcome) => store_keychain_passwords(&outcome.found, target),
        Err(error) => {
            println!("The system keychain could not be read, passwords were left there: {error}");
            MoveReport::default()
        }
    }
}

/// Stores passwords found in Tabby's keychain entries under the vault names SSH logins read.
/// Entries already in `target` are kept.
pub(crate) fn store_keychain_passwords(
    found: &[(KeychainLookup, Zeroizing<String>)],
    target: &mut Vault,
) -> MoveReport {
    let mut report = MoveReport::default();
    for (lookup, secret) in found {
        let key = format!("ssh/{}@{}:{}", lookup.account, lookup.host, lookup.port);
        if target.get(&key).is_some() {
            report.kept += 1;
        } else {
            target.set(&key, secret);
            report.moved += 1;
        }
    }
    report
}

/// Stores what the import brings besides the config: SSH passwords Tabby kept in the system
/// keychain, secret environment values and login script answers. They go to the app vault when
/// it exists, as the app then reads secrets there, else to the system keychain. Nothing that is
/// already stored is replaced, and Tabby's entries are never changed.
fn store_secrets(
    config: &dt_config::Config,
    secrets: &[ImportSecret],
    vault_path: &Path,
    target: &mut Option<Vault>,
) -> anyhow::Result<()> {
    use crate::import_keychain::{KeychainWrite, session};
    let lookups = keychain_lookups(config);
    let use_vault = target.is_some() || vault_path.exists();
    if lookups.is_empty() && secrets.is_empty() {
        return Ok(());
    }
    if !use_vault {
        let writes = secrets
            .iter()
            .map(|secret| KeychainWrite {
                url: format!("secret://{}", secret.key()),
                user: secret.name.clone(),
                secret: Zeroizing::new(secret.value().to_owned()),
            })
            .collect();
        let outcome = match session(lookups, writes, true) {
            Ok(outcome) => outcome,
            Err(error) => {
                bail!("the system keychain could not be used, nothing was imported: {error}")
            }
        };
        println!(
            "Secrets stored in the system keychain: {}. Already present and kept: {}",
            outcome.stored, outcome.kept
        );
        if let Some(error) = outcome.write_error {
            bail!("the system keychain stopped the copy after the entries above: {error}");
        }
        return Ok(());
    }
    if target.is_none() {
        *target = Some(open_target_vault(vault_path)?);
    }
    let Some(vault) = target.as_mut() else {
        return Ok(());
    };
    let mut report = import_keychain(config, vault);
    for secret in secrets {
        if vault.get(secret.key()).is_some() {
            report.kept += 1;
        } else {
            vault.set(secret.key(), secret.value());
            report.moved += 1;
        }
    }
    vault.save().context("could not save the DuskTerm vault")?;
    println!(
        "Secrets stored in the vault: {}. Already present and kept: {}",
        report.moved, report.kept
    );
    Ok(())
}

/// Runs the import if requested. Returns `None` for any other command line.
pub fn run_cli(args: &[String]) -> Option<anyhow::Result<()>> {
    let (first, rest) = args.split_first()?;
    (first == "--import-tabby").then(|| parse(rest).and_then(execute))
}

#[cfg(test)]
pub(crate) mod password_tests {
    #![allow(clippy::unwrap_used, clippy::format_collect)]
    use super::import_tabby_vault;
    use aes::Aes256;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use cbc::cipher::block_padding::Pkcs7;
    use cbc::cipher::{BlockEncryptMut, KeyIvInit};
    use dt_mod_tabby_import::{ImportError, MoveReport, StoredVault};
    use dt_secrets::{KdfParams, Vault};
    use sha2::Sha512;

    // Throwaway test passphrases and values, never real secrets.
    pub(crate) const TABBY_PHRASE: &str = "tabby test phrase";
    const BODY: &str = r#"{"secrets":[{"type":"ssh:password","key":{"user":"dusk","host":"lab.test","port":22},"value":"one"},{"type":"ssh:password","key":{"user":"dusk","host":"db.test","port":2222},"value":"two"}]}"#;

    pub(crate) fn stored() -> StoredVault {
        let (salt, iv) = ([3u8; 8], [4u8; 16]);
        let mut key = [0; 32];
        pbkdf2::pbkdf2_hmac::<Sha512>(TABBY_PHRASE.as_bytes(), &salt, 100_000, &mut key);
        let encrypted = cbc::Encryptor::<Aes256>::new(&key.into(), &iv.into())
            .encrypt_padded_vec_mut::<Pkcs7>(BODY.as_bytes());
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        StoredVault {
            version: 1,
            contents: STANDARD.encode(encrypted),
            key_salt: hex(&salt),
            iv: hex(&iv),
        }
    }

    fn target(name: &str) -> Vault {
        let dir = std::env::temp_dir().join(format!("dt-import-ui-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fast = KdfParams {
            memory_kib: 8,
            iterations: 1,
            parallelism: 1,
        };
        Vault::create(&dir.join("vault.bin"), "duskterm test phrase", fast).unwrap()
    }

    #[test]
    fn wrong_tabby_passphrase_is_reported() {
        let mut vault = target("wrong");
        let result = import_tabby_vault(&stored(), "not the phrase", &mut vault);
        assert!(
            matches!(result, Err(ImportError::VaultDecrypt)),
            "{result:?}"
        );
        assert_eq!(vault.keys(), Vec::<&str>::new());
    }

    #[test]
    fn vault_import_reports_counts() {
        let mut vault = target("counts");
        let report = import_tabby_vault(&stored(), TABBY_PHRASE, &mut vault).unwrap();
        assert_eq!(report, MoveReport { moved: 2, kept: 0 });
        assert_eq!(vault.get("ssh/dusk@db.test:2222"), Some("two"));
        // A second import keeps what is there.
        let again = import_tabby_vault(&stored(), TABBY_PHRASE, &mut vault).unwrap();
        assert_eq!(again, MoveReport { moved: 0, kept: 2 });
    }
}

#[cfg(all(test, feature = "ssh"))]
mod tests {
    use super::merge_known_hosts;
    use dt_mod_ssh::{HostKey, HostKeyStatus, KnownHosts};
    use dt_mod_tabby_import::KnownHost;

    fn tabby(algorithm: &str, fingerprint: &str) -> KnownHost {
        KnownHost {
            host: "10.0.0.5".to_owned(),
            port: 22,
            fingerprint: fingerprint.to_owned(),
            algorithm: Some(algorithm.to_owned()),
        }
    }

    #[test]
    fn keys_of_several_algorithms_are_all_imported() {
        let mut known = KnownHosts::in_memory();
        let hosts = [
            tabby("ecdsa-sha2-nistp256", "SHA256:ecdsa"),
            tabby("ssh-ed25519", "SHA256:ed"),
        ];
        assert_eq!(merge_known_hosts(&mut known, &hosts), (2, 0));
        let ed25519 = HostKey {
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: "SHA256:ed".to_owned(),
            public_key: None,
        };
        assert_eq!(
            known.status_of("10.0.0.5", 22, &ed25519),
            HostKeyStatus::Known
        );
        // Importing again changes nothing, and another key of a known algorithm conflicts.
        assert_eq!(merge_known_hosts(&mut known, &hosts), (0, 0));
        assert_eq!(
            merge_known_hosts(&mut known, &[tabby("ssh-ed25519", "SHA256:other")]),
            (0, 1)
        );
    }
}
