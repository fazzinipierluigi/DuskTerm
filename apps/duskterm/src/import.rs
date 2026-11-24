//! `duskterm --import-tabby`: preview by default, and never writes to Tabby's files.

use anyhow::{Context as _, bail};
use dt_config::{ConfigStore, config_dir};
use dt_mod_tabby_import::{Report, TabbyVault, decrypt_vault, move_secrets, plan_import};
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
    if let Some(secrets) = &secrets {
        let mut target = open_target_vault(&dir.join("vault.bin"))?;
        let moved = move_secrets(secrets, &mut target);
        target.save().context("could not save the DuskTerm vault")?;
        println!(
            "Secrets moved to the encrypted vault: {}. Already present and kept: {}",
            moved.moved, moved.kept
        );
    }
    backup(&store.path())?;
    *store.config_mut() = plan.config;
    store.save()?;
    println!("Import complete. Tabby's files were not changed.");
    Ok(())
}

/// Runs the import if requested. Returns `None` for any other command line.
pub fn run_cli(args: &[String]) -> Option<anyhow::Result<()>> {
    let (first, rest) = args.split_first()?;
    (first == "--import-tabby").then(|| parse(rest).and_then(execute))
}
