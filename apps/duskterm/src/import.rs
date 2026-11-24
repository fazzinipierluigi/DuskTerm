//! `duskterm --import-tabby`: preview by default, and never writes to Tabby's files.

use anyhow::{Context as _, bail};
use dt_config::{ConfigStore, config_dir};
use dt_mod_tabby_import::{
    EnvSecret, Report, TabbyVault, decrypt_vault, keychain_lookups, move_secrets, plan_import,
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

fn candidates() -> Vec<PathBuf> {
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
    if !config.exists() {
        return Ok(());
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
    println!("Backup: {}", target.display());
    Ok(())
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
    copy_keychain_passwords(&plan.config, &vault_path, &mut target)?;
    store_env_secrets(&plan.report.env_secrets, &vault_path, &mut target)?;
    backup(&store.path())?;
    *store.config_mut() = plan.config;
    store.save()?;
    println!("Import complete. Tabby's files were not changed.");
    Ok(())
}

/// Copies SSH passwords Tabby saved in the system keychain. They go to the app vault
/// when it exists, as the app then reads passwords there, else to the app keychain entry.
#[cfg(target_os = "linux")]
fn copy_keychain_passwords(
    config: &dt_config::Config,
    vault_path: &Path,
    target: &mut Option<Vault>,
) -> anyhow::Result<()> {
    use crate::import_keychain::{read_tabby, store_duskterm};
    let mut found = Vec::new();
    for lookup in keychain_lookups(config) {
        match read_tabby(&lookup.services, &lookup.account) {
            Ok(Some(password)) => found.push((lookup, password)),
            Ok(None) => {}
            Err(error) => {
                println!(
                    "The system keychain could not be read, passwords were left there: {error}"
                );
                return Ok(());
            }
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    let (mut copied, mut kept) = (0, 0);
    if target.is_some() || vault_path.exists() {
        if target.is_none() {
            *target = Some(open_target_vault(vault_path)?);
        }
        if let Some(vault) = target.as_mut() {
            for (lookup, password) in &found {
                let key = format!("ssh/{}@{}:{}", lookup.account, lookup.host, lookup.port);
                if vault.get(&key).is_some() {
                    kept += 1;
                } else {
                    vault.set(&key, password);
                    copied += 1;
                }
            }
            vault.save().context("could not save the DuskTerm vault")?;
        }
        println!(
            "Passwords copied from the system keychain to the vault: {copied}. Already present and kept: {kept}"
        );
    } else {
        for (lookup, password) in &found {
            let url = format!("ssh://{}@{}:{}", lookup.account, lookup.host, lookup.port);
            if store_duskterm(&url, &lookup.account, password)? {
                copied += 1;
            } else {
                kept += 1;
            }
        }
        println!(
            "Passwords copied in the system keychain: {copied}. Already present and kept: {kept}"
        );
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn copy_keychain_passwords(
    _: &dt_config::Config,
    _: &Path,
    _: &mut Option<Vault>,
) -> anyhow::Result<()> {
    println!("Passwords in the system keychain are imported on Linux only for now.");
    Ok(())
}

/// Stores environment values that look secret, where profiles read them on open: the vault
/// when it exists, else the system keychain. Existing values are kept.
fn store_env_secrets(
    secrets: &[EnvSecret],
    vault_path: &Path,
    target: &mut Option<Vault>,
) -> anyhow::Result<()> {
    if secrets.is_empty() {
        return Ok(());
    }
    let (mut stored, mut kept) = (0, 0);
    if target.is_some() || vault_path.exists() {
        if target.is_none() {
            *target = Some(open_target_vault(vault_path)?);
        }
        if let Some(vault) = target.as_mut() {
            for secret in secrets {
                if vault.get(&secret.key()).is_some() {
                    kept += 1;
                } else {
                    vault.set(&secret.key(), secret.value());
                    stored += 1;
                }
            }
            vault.save().context("could not save the DuskTerm vault")?;
        }
        println!(
            "Secret environment values stored in the vault: {stored}. Already present and kept: {kept}"
        );
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        for secret in secrets {
            let url = format!("secret://{}", secret.key());
            if crate::import_keychain::store_duskterm(&url, &secret.name, secret.value())? {
                stored += 1;
            } else {
                kept += 1;
            }
        }
        println!(
            "Secret environment values stored in the system keychain: {stored}. Already present and kept: {kept}"
        );
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    bail!("secret environment values need a vault here: run the import again with --vault")
}

/// Runs the import if requested. Returns `None` for any other command line.
pub fn run_cli(args: &[String]) -> Option<anyhow::Result<()>> {
    let (first, rest) = args.split_first()?;
    (first == "--import-tabby").then(|| parse(rest).and_then(execute))
}
