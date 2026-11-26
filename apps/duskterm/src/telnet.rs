//! Telnet profiles: a connection per pane, with login scripts, reconnect and restore as Tabby.

use crate::pane::{CancelCheck, Connector, PaneOptions};
use dt_config::TelnetProfile;
use dt_core::profiles::Profile;
use dt_mod_telnet::TelnetSession;
use dt_pty::{PtySink, TerminalBackend};
use std::sync::Arc;

/// Opens the profile's Telnet connection when the pane asks for it.
#[must_use]
pub(crate) fn connector(telnet: &TelnetProfile) -> Connector {
    let telnet = telnet.clone();
    Arc::new(move |cols, rows, sink: Arc<dyn PtySink>, _: CancelCheck| {
        let (sink, scripts) = crate::login_tee::wrap(&telnet.login_scripts, sink);
        let session = TelnetSession::connect(&telnet.host, telnet.port, cols, rows, sink)
            .map_err(|error| error_text(&error))?;
        let session = Arc::new(session) as Arc<dyn TerminalBackend>;
        if let Some(state) = &scripts {
            crate::login_tee::attach(state, &session);
        }
        Ok(session)
    })
}

/// Pane options for a Telnet profile, or `None` for other profiles.
#[must_use]
pub(crate) fn options(profile: &Profile) -> Option<PaneOptions> {
    let telnet = profile.telnet.as_ref()?;
    Some(PaneOptions {
        connector: Some(connector(telnet)),
        profile_id: Some(profile.id.clone()),
        title: Some(profile.name.clone()),
        fixed_title: profile.disable_dynamic_title,
        clear_on_connect: profile.clear_on_connect,
        reconnectable: true,
        connection: crate::connection_bar::connection(profile),
        ..PaneOptions::default()
    })
}

/// A Telnet failure in the interface language. The system's own message stays as it is.
pub(crate) fn error_text(error: &dt_mod_telnet::TelnetError) -> String {
    use dt_mod_telnet::TelnetError;
    match error {
        TelnetError::Connect(error) => dt_core::i18n::tr_with(
            "Connection failed: {error}",
            &[("error", &error.to_string())],
        ),
        TelnetError::Resolve => dt_core::i18n::tr("The host name could not be resolved").to_owned(),
    }
}
