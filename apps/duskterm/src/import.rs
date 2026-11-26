//! `duskterm --import-tabby`: preview by default, and never writes to Tabby's files.

use anyhow::{Context as _, bail};
use dt_config::{ConfigStore, config_dir};
use dt_mod_tabby_import::{
    ImportSecret, Report, TabbyVault, decrypt_vault, keychain_lookups, move_secrets, plan_import,
};
use dt_secrets::{KdfParams, Vault};
use std::fs;
use std::io::{IsTerminal, Write};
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

fn read_secret(prompt: &str) -> anyhow::Result<Zeroizing<String>> {
    if std::io::stdin().is_terminal() {
        return Ok(Zeroizing::new(rpassword::prompt_password(prompt)?));
    }
    let mut line = Zeroizing::new(String::new());
    std::io::stdin().read_line(&mut line)?;
    let trimmed = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(trimmed);
    Ok(line)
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
    let secrets: Option<TabbyVault> = match (&plan.vault, options.vault) {
        (Some(stored), true) => {
            let passphrase = read_secret("Tabby vault passphrase: ")?;
            Some(decrypt_vault(stored, &passphrase)?)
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
    if let Some(secrets) = &secrets {
        let mut vault = open_target_vault(&vault_path)?;
        let moved = move_secrets(secrets, &mut vault);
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
    let Ok(mut known) = dt_mod_ssh::KnownHosts::load(&crate::ssh::known_hosts_path()) else {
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
        });
        let status = match &key {
            Some(key) => known.status_of(&host.host, host.port, key),
            None => known.status(&host.host, host.port, &host.fingerprint),
        };
        match status {
            HostKeyStatus::Known => {}
            HostKeyStatus::Changed => conflicts += 1,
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
    let writes = if use_vault {
        Vec::new()
    } else {
        secrets
            .iter()
            .map(|secret| KeychainWrite {
                url: format!("secret://{}", secret.key()),
                user: secret.name.clone(),
                secret: Zeroizing::new(secret.value().to_owned()),
            })
            .collect()
    };
    let needs_session = !lookups.is_empty() || !writes.is_empty();
    let outcome = if needs_session {
        match session(lookups, writes, !use_vault) {
            Ok(outcome) => outcome,
            Err(error) if use_vault => {
                println!(
                    "The system keychain could not be read, passwords were left there: {error}"
                );
                crate::import_keychain::KeychainOutcome::default()
            }
            Err(error) => {
                bail!("the system keychain could not be used, nothing was imported: {error}")
            }
        }
    } else {
        crate::import_keychain::KeychainOutcome::default()
    };
    if !use_vault {
        println!(
            "Secrets stored in the system keychain: {}. Already present and kept: {}",
            outcome.stored, outcome.kept
        );
        return Ok(());
    }
    if target.is_none() {
        *target = Some(open_target_vault(vault_path)?);
    }
    let Some(vault) = target.as_mut() else {
        return Ok(());
    };
    let (mut stored, mut kept) = (0, 0);
    let found = outcome.found.iter().map(|(lookup, secret)| {
        (
            format!("ssh/{}@{}:{}", lookup.account, lookup.host, lookup.port),
            secret.as_str(),
        )
    });
    let imported = secrets
        .iter()
        .map(|secret| (secret.key().to_owned(), secret.value()));
    for (key, value) in found.chain(imported) {
        if vault.get(&key).is_some() {
            kept += 1;
        } else {
            vault.set(&key, value);
            stored += 1;
        }
    }
    vault.save().context("could not save the DuskTerm vault")?;
    println!("Secrets stored in the vault: {stored}. Already present and kept: {kept}");
    Ok(())
}

/// Runs the import if requested. Returns `None` for any other command line.
pub fn run_cli(args: &[String]) -> Option<anyhow::Result<()>> {
    let (first, rest) = args.split_first()?;
    (first == "--import-tabby").then(|| parse(rest).and_then(execute))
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
