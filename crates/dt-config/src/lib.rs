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
    Appearance, Bell, Config, CursorStyle, General, LocalState, LoginScript, ProfileConfig,
    ProfileGroup, RightClick, SchemeMode, SerialProfile, SessionEnd, SshAuth, SshProfile,
    SshSettings, TabsLocation, TelnetProfile, TerminalSettings, WindowFrame,
};
pub use store::{ConfigError, ConfigStore, LoadReport, LoadStatus, write_atomic};
