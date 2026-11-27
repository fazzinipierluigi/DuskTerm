//! Versioned configuration: schema, migrations and atomic storage.
#![allow(
    clippy::struct_excessive_bools,
    reason = "settings are independent flags"
)]

mod migrate;
mod paths;
mod schema;
mod store;

pub use migrate::CURRENT_VERSION;
pub use paths::{config_dir, data_dir};
pub use schema::{
    AgentType, Appearance, Bell, Config, CursorStyle, CustomColorScheme, DEFAULT_LIGHT_UI_THEME,
    DEFAULT_UI_THEME, Dock, FOLLOW_SCHEME, FOLLOW_SYSTEM, FOLLOW_UI_THEME, ForwardKind,
    ForwardedPort, General, LinkModifier, LocalState, LoginScript, PaneHeader, ProfileConfig,
    ProfileGroup, RightClick, SchemeMode, SerialInputMode, SerialNewlines, SerialOutputMode,
    SerialProfile, SessionEnd, SshAuth, SshProfile, SshSettings, TabsLocation, TelnetProfile,
    TerminalSettings, WindowFrame,
};
pub use store::{
    ConfigError, ConfigStore, LoadReport, LoadStatus, save_text, validate_text, write_atomic,
};

/// Checks configuration text as the settings page shows it: `Err` holds the parser's message.
///
/// # Errors
/// When the text is not valid TOML for this schema.
pub fn check_config_text(text: &str) -> Result<(), String> {
    validate_text(text)
        .map(|_| ())
        .map_err(|error| match error {
            ConfigError::Invalid(message) => message,
            other => other.to_string(),
        })
}

/// The default configuration as TOML, for the read-only Defaults view.
#[must_use]
pub fn default_config_text() -> String {
    toml::to_string_pretty(&Config::default()).unwrap_or_default()
}
