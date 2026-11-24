//! `DuskTerm` auto sudo password module: finds sudo password prompts in SSH output, as Tabby's
//! `tabby-auto-sudo-password` (MIT). The prompt patterns follow that plugin.

use dt_module_api::{
    Activation, ActiveModule, CommandOutcome, Module, ModuleContext, ModuleManifest,
};
use regex_lite::Regex;
use std::sync::OnceLock;

/// Module id, also the key under `[modules]` in the config.
pub const ID: &str = "auto-sudo-password";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "Auto sudo password",
    description: "Offers the saved SSH password at sudo prompts in SSH tabs",
    depends_on: &[],
    activation: &[Activation::OnProfileType("ssh")],
    commands: &[],
    default_enabled: true,
    estimated_kib: 24,
};

/// The module instance. The app watches SSH output only while it is enabled.
pub static MODULE: AutoSudo = AutoSudo;

/// Holds no state: each SSH tab owns its matcher.
pub struct AutoSudo;

struct Active;

impl Module for AutoSudo {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Err("auto sudo password has no commands".to_owned())
    }
}

/// Lines longer than this are ignored until the next line break.
const MAX_PROMPT_LENGTH: usize = 4096;
/// Matching is attempted only on lines that contain this, in any case.
const SUDO_PROMPT_MARKER: &str = "[sudo";

/// Sudo password prompts. The capture is the user name; sudo-rs prompts have none.
const PATTERNS: [&str; 20] = [
    r"(?im)^\[sudo\] password for ([^:]+):\s*$",
    r"(?im)^\[sudo\] Passwort für ([^:]+):\s*$",
    r"(?im)^\[sudo\] Mot de passe de ([^:]+)\s+:\s*$",
    r"(?im)^\[sudo\] [Cc]ontraseña para ([^:]+):\s*$",
    r"(?im)^\[sudo\] [Ss]enha para ([^:]+):\s*$",
    r"(?im)^\[sudo\] [Pp]assword di ([^:]+):\s*$",
    r"(?im)^\[sudo\] ([^\s]+) 的密码[：:]\s*$",
    r"(?im)^\[sudo\] ([^\s]+) 的密碼[：:]\s*$",
    r"(?im)^\[sudo\] ([^\s]+) のパスワード[：:]\s*$",
    r"(?im)^\[sudo\] ([^\s]+) 암호[：:]\s*$",
    r"(?im)^\[sudo\] пароль для ([^:]+):\s*$",
    r"(?im)^\[sudo\] hasło użytkownika ([^:]+):\s*$",
    r"(?im)^\[sudo\] ([^\s]+) için parola:\s*$",
    r"(?im)^\[sudo\] [Hh]eslo pro ([^:]+):\s*$",
    r"(?im)^\[sudo\] lösenord för ([^:]+):\s*$",
    r"(?im)^\[sudo\] adgangskode for ([^:]+):\s*$",
    r"(?im)^\[sudo\] kata sandi untuk ([^:]+):\s*$",
    r"(?im)^\[sudo\] пароль до ([^:]+):\s*$",
    r"(?im)^\[sudo\] lozinka za ([^:]+):\s*$",
    r"(?im)^\[sudo: authenticate\] .+?[：:]\s*$",
];

fn patterns() -> &'static [Regex] {
    static COMPILED: OnceLock<Vec<Regex>> = OnceLock::new();
    COMPILED.get_or_init(|| {
        PATTERNS
            .iter()
            .filter_map(|pattern| Regex::new(pattern).ok())
            .collect()
    })
}

/// Follows terminal output and reports a sudo password prompt on the current line.
#[derive(Debug, Default)]
pub struct SudoPromptMatcher {
    line: Vec<u8>,
    overlong: bool,
    last_pattern: usize,
}

impl SudoPromptMatcher {
    /// Feeds output. Returns the user name of a prompt that just completed, or an empty
    /// name for sudo-rs prompts. Each prompt is reported once.
    pub fn push(&mut self, bytes: &[u8]) -> Option<String> {
        let tail = match bytes.iter().rposition(|byte| matches!(byte, b'\n' | b'\r')) {
            Some(index) => {
                self.line.clear();
                self.overlong = false;
                &bytes[index + 1..]
            }
            None => bytes,
        };
        if self.overlong || self.line.len() + tail.len() > MAX_PROMPT_LENGTH {
            self.line.clear();
            self.overlong = true;
            return None;
        }
        self.line.extend_from_slice(tail);
        let text = String::from_utf8_lossy(&self.line);
        if !text.to_lowercase().contains(SUDO_PROMPT_MARKER) {
            return None;
        }
        let patterns = patterns();
        for offset in 0..patterns.len() {
            let index = (self.last_pattern + offset) % patterns.len();
            if let Some(found) = patterns[index].captures(&text) {
                let user = found.get(1).map_or("", |user| user.as_str()).to_owned();
                self.last_pattern = index;
                self.line.clear();
                return Some(user);
            }
        }
        None
    }

    /// Forgets the partial line. Called on every key the user types.
    pub fn reset(&mut self) {
        self.line.clear();
        self.overlong = false;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_pattern_compiles() {
        assert_eq!(super::patterns().len(), super::PATTERNS.len());
    }
}
