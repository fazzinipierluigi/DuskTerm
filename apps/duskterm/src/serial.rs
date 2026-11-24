//! Serial profiles: a port per pane, with login scripts, reconnect and restore as Tabby.

use crate::pane::{CancelCheck, Connector, PaneOptions};
use dt_config::SerialProfile;
use dt_core::profiles::Profile;
use dt_mod_serial::{NewlineMode, OutputMode, SerialConfig, SerialSession};
use dt_pty::{PtySink, TerminalBackend};
use std::sync::Arc;

/// Opens the profile's port when the pane asks for it.
#[must_use]
pub(crate) fn connector(serial: &SerialProfile) -> Connector {
    let serial = serial.clone();
    Arc::new(move |_, _, sink: Arc<dyn PtySink>, _: CancelCheck| {
        let (sink, scripts) = crate::login_tee::wrap(&serial.login_scripts, sink);
        let config = SerialConfig {
            path: serial.port.clone(),
            baud: serial.baud,
            newline: NewlineMode::Cr,
            output: OutputMode::Text,
            timestamps: false,
        };
        let session = SerialSession::open(&config, sink).map_err(|error| error.to_string())?;
        let session = Arc::new(session) as Arc<dyn TerminalBackend>;
        if let Some(state) = &scripts {
            crate::login_tee::attach(state, &session);
        }
        Ok(session)
    })
}

/// Pane options for a serial profile, or `None` for other profiles.
#[must_use]
pub(crate) fn options(profile: &Profile) -> Option<PaneOptions> {
    let serial = profile.serial.as_ref()?;
    Some(PaneOptions {
        connector: Some(connector(serial)),
        profile_id: Some(profile.id.clone()),
        title: Some(profile.name.clone()),
        fixed_title: profile.disable_dynamic_title,
        clear_on_connect: profile.clear_on_connect,
        reconnectable: true,
        ..PaneOptions::default()
    })
}
