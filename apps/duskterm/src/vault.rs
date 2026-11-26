//! The vault as Tabby uses it: set up in Settings, unlocked on first use, and remembered for a
//! chosen time while the app is open. The passphrase is never stored.

use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;
use dt_config::config_dir;
use dt_core::i18n::{tr, tr_with};
use dt_secrets::{KdfParams, Vault, VaultError};
use gpui::{Context, Window};
use std::path::PathBuf;
use std::time::Duration;
use zeroize::Zeroizing;

/// Reads a passphrase on the command line: hidden on a terminal, else one line of stdin.
pub(crate) fn read_secret(prompt: &str) -> anyhow::Result<Zeroizing<String>> {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        return Ok(Zeroizing::new(rpassword::prompt_password(prompt)?));
    }
    let mut line = Zeroizing::new(String::new());
    std::io::stdin().read_line(&mut line)?;
    let trimmed = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(trimmed);
    Ok(line)
}

/// Help text for the vault command.
pub const USAGE: &str =
    "      vault list     List the names of the vault entries, never their values";

/// `duskterm vault list`: the entry names after the passphrase, one per line. Values are never
/// printed. Returns `None` for any other command line.
pub fn run_cli(args: &[String]) -> Option<anyhow::Result<()>> {
    if args.first().map(String::as_str) != Some("vault") {
        return None;
    }
    Some(list_entries(args.get(1..).unwrap_or_default()))
}

fn list_entries(args: &[String]) -> anyhow::Result<()> {
    if !matches!(args, [command] if command == "list") {
        anyhow::bail!("usage: duskterm vault list");
    }
    let path = config_dir().join("vault.bin");
    if !path.exists() {
        anyhow::bail!("no vault is set up");
    }
    let passphrase = read_secret("Vault passphrase: ")?;
    let vault = Vault::open(&path, &passphrase)?;
    drop(passphrase);
    let mut keys = vault.keys();
    keys.sort_unstable();
    for key in keys {
        // Names may come from an import, so they must not drive the terminal.
        let shown: String = key
            .chars()
            .map(|c| if c.is_control() { '?' } else { c })
            .collect();
        println!("{shown}");
    }
    Ok(())
}

/// Remember choices of the unlock prompt, in minutes, as Tabby's. 0 is "Do not remember".
pub(crate) const REMEMBER_MINUTES: [u32; 7] = [0, 1, 5, 15, 60, 1440, 10080];
/// Tabby remembers the passphrase for 1 minute unless told otherwise.
pub(crate) const DEFAULT_REMEMBER: usize = 1;

/// Something to do once the vault is unlocked. `true` when it is open.
pub(crate) type VaultOp =
    Box<dyn FnOnce(&mut Workspace, bool, &mut Window, &mut Context<Workspace>)>;

/// What a row of the Settings Vault page does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VaultAction {
    Setup,
    Unlock,
    ChangePassphrase,
    Erase,
    Secret(String),
}

/// One line of the Settings Vault page.
#[derive(Clone, Debug)]
pub struct VaultRow {
    pub label: String,
    pub value: String,
    pub action: Option<VaultAction>,
}

/// The vault of this app, locked or not.
pub(crate) struct VaultSession {
    path: PathBuf,
    pub(crate) unlocked: Option<Vault>,
    waiting: Vec<VaultOp>,
    prompting: bool,
    /// Index into [`REMEMBER_MINUTES`], kept while the app runs.
    pub(crate) remember: usize,
    /// Invalidates the timer of an earlier unlock.
    unlock_generation: u64,
}

impl Default for VaultSession {
    fn default() -> Self {
        Self {
            path: config_dir().join("vault.bin"),
            unlocked: None,
            waiting: Vec::new(),
            prompting: false,
            remember: DEFAULT_REMEMBER,
            unlock_generation: 0,
        }
    }
}

impl VaultSession {
    /// Whether a vault was set up. Tabby then keeps secrets there instead of the keychain.
    pub(crate) fn exists(&self) -> bool {
        self.path.exists()
    }
}

/// The unlock prompt's remember line.
#[must_use]
pub(crate) fn remember_label(index: usize) -> String {
    let minutes = REMEMBER_MINUTES.get(index).copied().unwrap_or(0);
    let time = match minutes {
        0 => return tr("Do not remember").to_owned(),
        1440.. => plural(minutes / 1440, ("day", "days")),
        60.. => plural(minutes / 60, ("hour", "hours")),
        _ => tr_with("{minutes} min", &[("minutes", &minutes.to_string())]),
    };
    tr_with(
        "Remember for {time} while DuskTerm is open",
        &[("time", &time)],
    )
}

fn plural(count: u32, (one, many): (&str, &str)) -> String {
    let unit = if count == 1 { one } else { many };
    format!("{count} {}", tr(unit))
}

/// Vault entry of an SSH password, the name the Tabby import uses too.
#[must_use]
#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
pub(crate) fn ssh_password_key(user: &str, host: &str, port: u16) -> String {
    format!("ssh/{user}@{host}:{port}")
}

/// How the Settings page names a vault entry, as Tabby's labels.
#[must_use]
pub(crate) fn secret_label(key: &str) -> String {
    if let Some(login) = key.strip_prefix("ssh/") {
        return tr_with("SSH password for {login}", &[("login", login)]);
    }
    if let Some(rest) = key.strip_prefix("tabby/") {
        let kind = rest.split('/').next().unwrap_or(rest);
        return tr_with("Imported secret of type {kind}", &[("kind", kind)]);
    }
    tr_with("Secret {key}", &[("key", key)])
}

fn remember_for(index: usize) -> Duration {
    let minutes = REMEMBER_MINUTES.get(index).copied().unwrap_or(0);
    // "Do not remember" still keeps the vault for one second, as Tabby, so the waiting
    // operations can finish.
    Duration::from_secs(u64::from(minutes) * 60).max(Duration::from_secs(1))
}

fn notice(
    workspace: &mut Workspace,
    message: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let items = vec![PaletteItem {
        id: String::new(),
        title: message.to_owned(),
        detail: None,
    }];
    workspace.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
}

impl Workspace {
    /// Runs `op` with the vault unlocked, asking for the passphrase first if needed.
    /// Without a vault, or when the unlock is cancelled or fails, `op` gets `false`.
    pub(crate) fn with_vault(&mut self, op: VaultOp, window: &mut Window, cx: &mut Context<Self>) {
        if !self.vault.exists() {
            return op(self, false, window, cx);
        }
        if self.vault.unlocked.is_some() {
            return op(self, true, window, cx);
        }
        self.vault.waiting.push(op);
        if !self.vault.prompting {
            self.vault.prompting = true;
            self.open_overlay(
                PaletteKind::VaultUnlock,
                Vec::new(),
                String::new(),
                window,
                cx,
            );
            let remember = self.vault.remember;
            if let Some((palette, _)) = &self.overlay {
                palette.update(cx, |palette, _| palette.remember_index = remember);
            }
        }
    }

    /// As [`Self::with_vault`], but without a vault it asks for a new master passphrase first,
    /// as Tabby does before it stores a secret.
    #[cfg_attr(not(feature = "tabby-import"), allow(dead_code))]
    pub(crate) fn with_vault_or_setup(
        &mut self,
        op: VaultOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vault.exists() {
            return self.with_vault(op, window, cx);
        }
        self.vault.waiting.push(op);
        if !self.vault.prompting {
            self.vault.prompting = true;
            self.open_overlay(PaletteKind::VaultNew, Vec::new(), String::new(), window, cx);
        }
    }

    /// The new passphrase prompt was closed without one.
    pub(crate) fn on_vault_setup_cancelled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vault.prompting && !self.vault.exists() {
            self.run_waiting(false, window, cx);
        }
    }

    /// Runs `work` on the open vault off the UI thread, then `done` with its result, or `None`
    /// when the vault is locked. The vault comes back afterwards unless it was locked or
    /// unlocked again meanwhile.
    #[cfg_attr(not(feature = "tabby-import"), allow(dead_code))]
    pub(crate) fn vault_in_background<R: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut Vault) -> R + Send + 'static,
        done: impl FnOnce(&mut Self, Option<R>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut vault) = self.vault.unlocked.take() else {
            return done(self, None, window, cx);
        };
        let generation = self.vault.unlock_generation;
        cx.spawn_in(window, async move |this, cx| {
            let (vault, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = work(&mut vault);
                    (vault, result)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.vault.unlock_generation == generation && this.vault.unlocked.is_none() {
                    this.vault.unlocked = Some(vault);
                }
                this.refresh_vault_rows(cx);
                done(this, Some(result), window, cx);
            });
        })
        .detach();
    }

    fn run_waiting(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.vault.prompting = false;
        for op in std::mem::take(&mut self.vault.waiting) {
            op(self, open, window, cx);
        }
        self.refresh_vault_rows(cx);
    }

    /// The unlock prompt was cancelled.
    pub(crate) fn on_vault_unlock_cancelled(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_waiting(false, window, cx);
    }

    /// Opens the vault off the UI thread: Argon2id is slow by design.
    pub(crate) fn on_vault_passphrase(
        &mut self,
        passphrase: &str,
        remember: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vault.remember = remember;
        let path = self.vault.path.clone();
        let passphrase = Zeroizing::new(passphrase.to_owned());
        cx.spawn_in(window, async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move { Vault::open(&path, &passphrase) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok(vault) => {
                    this.keep_unlocked(vault, cx);
                    this.run_waiting(true, window, cx);
                }
                Err(error) => {
                    this.run_waiting(false, window, cx);
                    if this.overlay.is_none() {
                        let message = match error {
                            VaultError::Decrypt => tr("Incorrect passphrase").to_owned(),
                            error => format!("{}: {}", tr("Vault"), error_text(&error)),
                        };
                        notice(this, &message, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Keeps the vault open for the remember time, then drops it with its keys.
    fn keep_unlocked(&mut self, vault: Vault, cx: &mut Context<Self>) {
        self.vault.unlocked = Some(vault);
        self.vault.unlock_generation += 1;
        let generation = self.vault.unlock_generation;
        let wait = remember_for(self.vault.remember);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.vault.unlock_generation == generation {
                    this.vault.unlocked = None;
                    // A vault out in the background must not come back after the lock.
                    this.vault.unlock_generation += 1;
                    this.refresh_vault_rows(cx);
                }
            });
        })
        .detach();
    }

    /// Sets up a new vault, or changes the passphrase of the open one.
    pub(crate) fn on_vault_new_passphrase(
        &mut self,
        passphrase: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if passphrase.is_empty() {
            return self.on_vault_setup_cancelled(window, cx);
        }
        let path = self.vault.path.clone();
        let passphrase = Zeroizing::new(passphrase.to_owned());
        let current = self.vault.unlocked.take();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let vault = match current {
                        Some(mut vault) => {
                            vault.change_passphrase(&passphrase)?;
                            vault
                        }
                        None => Vault::create(&path, &passphrase, KdfParams::DEFAULT)?,
                    };
                    vault.save()?;
                    Ok::<_, VaultError>(vault)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(vault) => {
                    this.keep_unlocked(vault, cx);
                    // What waited for the new vault (an import) runs now.
                    if this.vault.prompting {
                        this.run_waiting(true, window, cx);
                    }
                    this.refresh_vault_rows(cx);
                }
                Err(error) => {
                    if this.vault.prompting {
                        this.run_waiting(false, window, cx);
                    }
                    notice(
                        this,
                        &format!("{}: {}", tr("Vault"), error_text(&error)),
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// Runs a Settings Vault page row.
    pub(crate) fn on_vault_action(
        &mut self,
        action: &VaultAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            VaultAction::Setup => {
                self.open_overlay(PaletteKind::VaultNew, Vec::new(), String::new(), window, cx);
            }
            VaultAction::Unlock => self.with_vault(Box::new(|_, _, _, _| {}), window, cx),
            VaultAction::ChangePassphrase => self.with_vault(
                Box::new(|this, open, window, cx| {
                    if open {
                        this.open_overlay(
                            PaletteKind::VaultNew,
                            Vec::new(),
                            String::new(),
                            window,
                            cx,
                        );
                    }
                }),
                window,
                cx,
            ),
            VaultAction::Erase => {
                // Keep comes first, so a stray Enter never deletes the vault.
                let items = vec![
                    PaletteItem {
                        id: "keep".to_owned(),
                        title: "Keep".to_owned(),
                        detail: Some(tr("Delete vault contents?").to_owned()),
                    },
                    PaletteItem {
                        id: "delete".to_owned(),
                        title: "Delete".to_owned(),
                        detail: None,
                    },
                ];
                self.open_overlay(PaletteKind::VaultErase, items, String::new(), window, cx);
            }
            VaultAction::Secret(key) => {
                let items = vec![
                    PaletteItem {
                        id: String::new(),
                        title: "Cancel".to_owned(),
                        detail: Some(secret_label(key)),
                    },
                    PaletteItem {
                        id: format!("show:{key}"),
                        title: "Show".to_owned(),
                        detail: None,
                    },
                    PaletteItem {
                        id: format!("delete:{key}"),
                        title: "Delete".to_owned(),
                        detail: None,
                    },
                ];
                self.open_overlay(PaletteKind::VaultSecret, items, String::new(), window, cx);
            }
        }
    }

    /// Erases the vault file and forgets its keys.
    pub(crate) fn on_vault_erase(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if id != "delete" {
            return;
        }
        self.vault.unlocked = None;
        self.vault.unlock_generation += 1;
        if let Err(error) = std::fs::remove_file(&self.vault.path) {
            notice(self, &format!("{}: {error}", tr("Vault")), window, cx);
        }
        self.refresh_vault_rows(cx);
    }

    /// Shows or deletes one vault entry.
    pub(crate) fn on_vault_secret(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = id.strip_prefix("show:").map(str::to_owned) {
            self.with_vault(
                Box::new(move |this, open, window, cx| {
                    let value = this
                        .vault
                        .unlocked
                        .as_ref()
                        .filter(|_| open)
                        .and_then(|vault| vault.get(&key))
                        .map(str::to_owned);
                    if let Some(value) = value {
                        notice(this, &value, window, cx);
                    }
                }),
                window,
                cx,
            );
        } else if let Some(key) = id.strip_prefix("delete:").map(str::to_owned) {
            self.with_vault(
                Box::new(move |this, open, window, cx| {
                    if open {
                        this.vault_update(window, cx, |vault| {
                            vault.remove(&key);
                        });
                    }
                }),
                window,
                cx,
            );
        }
    }

    /// Changes the open vault and saves it.
    pub(crate) fn vault_update(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vault),
    ) {
        let Some(vault) = self.vault.unlocked.as_mut() else {
            return;
        };
        change(vault);
        if let Err(error) = vault.save() {
            notice(
                self,
                &format!("{}: {}", tr("Vault"), error_text(&error)),
                window,
                cx,
            );
        }
        self.refresh_vault_rows(cx);
    }

    /// Rows of the Settings Vault page, as Tabby's vault tab.
    pub(crate) fn vault_rows(&self) -> Vec<VaultRow> {
        let row = |label: &str, value: &str, action: Option<VaultAction>| VaultRow {
            label: label.to_owned(),
            value: value.to_owned(),
            action,
        };
        if !self.vault.exists() {
            return vec![row(
                "Vault is not configured",
                "Set master passphrase",
                Some(VaultAction::Setup),
            )];
        }
        let Some(vault) = &self.vault.unlocked else {
            return vec![row(
                "Vault is locked",
                "Show vault contents",
                Some(VaultAction::Unlock),
            )];
        };
        let mut rows = vec![
            row(
                "Change the master passphrase",
                "",
                Some(VaultAction::ChangePassphrase),
            ),
            row("Erase the Vault", "", Some(VaultAction::Erase)),
        ];
        let keys = vault.keys();
        if keys.is_empty() {
            rows.push(row("Vault is empty", "", None));
        }
        rows.extend(keys.into_iter().map(|key| VaultRow {
            label: secret_label(key),
            value: tr("Show or delete").to_owned(),
            action: Some(VaultAction::Secret(key.to_owned())),
        }));
        rows
    }
}

/// A vault failure in the interface language. The system's own message stays as it is.
pub(crate) fn error_text(error: &VaultError) -> String {
    use dt_core::i18n::tr_with;
    match error {
        VaultError::Io(error) => tr_with(
            "Vault I/O failed: {detail}",
            &[("detail", &error.to_string())],
        ),
        VaultError::AlreadyExists => tr("A vault already exists at this path").to_owned(),
        VaultError::Decrypt => tr("Wrong passphrase, or the vault was modified").to_owned(),
        VaultError::Corrupt(detail) => {
            tr_with("The vault file is damaged: {detail}", &[("detail", detail)])
        }
        VaultError::NewerVersion(version) => tr_with(
            "The vault was written by a newer version (format {version})",
            &[("version", &version.to_string())],
        ),
        VaultError::Crypto => tr("Cryptographic operation failed").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remember_defaults_to_one_minute() {
        assert_eq!(REMEMBER_MINUTES[DEFAULT_REMEMBER], 1);
        assert_eq!(
            remember_label(DEFAULT_REMEMBER),
            "Remember for 1 min while DuskTerm is open"
        );
    }

    #[test]
    fn remember_labels_follow_tabby() {
        let labels: Vec<String> = (0..REMEMBER_MINUTES.len()).map(remember_label).collect();
        assert_eq!(
            labels,
            [
                "Do not remember",
                "Remember for 1 min while DuskTerm is open",
                "Remember for 5 min while DuskTerm is open",
                "Remember for 15 min while DuskTerm is open",
                "Remember for 1 hour while DuskTerm is open",
                "Remember for 1 day while DuskTerm is open",
                "Remember for 7 days while DuskTerm is open",
            ]
        );
    }

    #[test]
    fn do_not_remember_still_lasts_one_second() {
        assert_eq!(remember_for(0), Duration::from_secs(1));
        assert_eq!(remember_for(4), Duration::from_secs(3600));
    }

    #[test]
    fn ssh_passwords_share_the_import_names() {
        assert_eq!(ssh_password_key("dusk", "h", 22), "ssh/dusk@h:22");
        assert_eq!(secret_label("ssh/dusk@h:22"), "SSH password for dusk@h:22");
        assert_eq!(
            secret_label("tabby/ssh:key-passphrase/{\"hash\":\"x\"}"),
            "Imported secret of type ssh:key-passphrase"
        );
    }
}
