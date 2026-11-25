//! The AI chat: its settings, the agent thread and the panel. Nothing here runs, allocates or
//! connects until the module is on and the user opens the chat.

mod bridge;
#[cfg(feature = "mcp-server")]
pub(crate) mod mcp;
mod panel;
pub(crate) mod serve;

pub(crate) use panel::{AiChat, AiChatEvent};
pub(crate) use serve::AiSession;

/// Work waiting for the agent to start.
pub(crate) type AfterStart = Box<
    dyn FnOnce(&mut crate::workspace::Workspace, &mut gpui::Context<crate::workspace::Workspace>),
>;

use dt_config::Config;
use dt_mod_ai::policy::ApprovalMode;
use dt_mod_ai::providers::ProviderKind;

/// Providers in the settings' order, with their config names.
pub(crate) const PROVIDERS: [(ProviderKind, &str, &str); 3] = [
    (ProviderKind::Anthropic, "anthropic", "Anthropic"),
    (ProviderKind::OpenAi, "openai", "OpenAI or compatible"),
    (ProviderKind::Gemini, "gemini", "Google Gemini"),
];

/// Approval modes in the settings' order, with their config names.
pub(crate) const MODES: [(ApprovalMode, &str, &str); 3] = [
    (ApprovalMode::AskAlways, "ask_always", "Ask every time"),
    (ApprovalMode::Allowlist, "allowlist", "Allowlist"),
    (
        ApprovalMode::AutoWithBlocklist,
        "auto_with_blocklist",
        "Automatic with blocklist",
    ),
];

/// `[module_settings.ai]`, read leniently: a missing or wrong value takes its default.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AiSettings {
    pub provider: ProviderKind,
    pub base_url: String,
    pub model: String,
    pub mode: ApprovalMode,
    pub allowlist: Vec<String>,
}

fn table(config: &Config) -> Option<&toml::Table> {
    config.module_settings.get("ai")
}

fn text(config: &Config, key: &str) -> Option<String> {
    table(config)?
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Sets one text value of `[module_settings.ai]`; empty removes it.
pub(crate) fn set_text(config: &mut Config, key: &str, value: &str) {
    let table = config.module_settings.entry("ai".to_owned()).or_default();
    if value.trim().is_empty() {
        table.remove(key);
    } else {
        table.insert(key.to_owned(), toml::Value::String(value.trim().to_owned()));
    }
}

impl AiSettings {
    pub(crate) fn read(config: &Config) -> Self {
        let provider = text(config, "provider")
            .and_then(|name| PROVIDERS.iter().find(|(_, id, _)| *id == name))
            .map_or(ProviderKind::Anthropic, |(kind, _, _)| *kind);
        let mode = text(config, "approval")
            .and_then(|name| MODES.iter().find(|(_, id, _)| *id == name))
            .map_or(ApprovalMode::AskAlways, |(mode, _, _)| *mode);
        let allowlist = table(config)
            .and_then(|table| table.get("allowlist"))
            .and_then(toml::Value::as_array)
            .map_or_else(Vec::new, |items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            });
        Self {
            provider,
            base_url: text(config, "base_url").unwrap_or_default(),
            model: text(config, "model").unwrap_or_else(|| default_model(provider).to_owned()),
            mode,
            allowlist,
        }
    }

    /// The vault or keychain entry of this provider's key.
    pub(crate) fn key_name(&self) -> String {
        key_name(self.provider)
    }
}

pub(crate) fn key_name(provider: ProviderKind) -> String {
    let id = PROVIDERS
        .iter()
        .find(|(kind, _, _)| *kind == provider)
        .map_or("ai", |(_, id, _)| id);
    format!("ai:{id}")
}

/// A sensible first model per provider; the user can type any other.
pub(crate) const fn default_model(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Anthropic => "claude-sonnet-5-5",
        ProviderKind::OpenAi | ProviderKind::Gemini => "",
    }
}

/// The provider's name in config, for the settings rows.
pub(crate) fn provider_index(config: &Config) -> usize {
    let provider = AiSettings::read(config).provider;
    PROVIDERS
        .iter()
        .position(|(kind, _, _)| *kind == provider)
        .unwrap_or(0)
}

pub(crate) fn mode_index(config: &Config) -> usize {
    let mode = AiSettings::read(config).mode;
    MODES
        .iter()
        .position(|(candidate, _, _)| *candidate == mode)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_to_anthropic_and_ask_always() {
        let settings = AiSettings::read(&Config::default());
        assert_eq!(settings.provider, ProviderKind::Anthropic);
        assert_eq!(settings.mode, ApprovalMode::AskAlways);
        assert_eq!(settings.model, "claude-sonnet-5-5");
        assert_eq!(settings.key_name(), "ai:anthropic");
    }

    #[test]
    fn settings_round_trip_through_module_settings() {
        let mut config = Config::default();
        set_text(&mut config, "provider", "openai");
        set_text(&mut config, "base_url", "http://localhost:11434/v1");
        set_text(&mut config, "model", "qwen3");
        let settings = AiSettings::read(&config);
        assert_eq!(settings.provider, ProviderKind::OpenAi);
        assert_eq!(settings.base_url, "http://localhost:11434/v1");
        assert_eq!(settings.model, "qwen3");
        set_text(&mut config, "model", "");
        assert_eq!(AiSettings::read(&config).model, "");
    }
}
