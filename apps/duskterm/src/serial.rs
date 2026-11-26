//! Serial profiles: a port per pane, with login scripts, reconnect and restore as Tabby.

use crate::pane::{CancelCheck, Connector, PaneOptions};
use dt_config::{SerialInputMode, SerialNewlines, SerialOutputMode, SerialProfile};
use dt_core::i18n::{tr, tr_with};
use dt_core::profiles::Profile;
use dt_mod_serial::{
    InputMode, LineEditor, NewlineConversion, OutputMode, SerialConfig, SerialSession,
    SharedEditor, service_line,
};
use dt_pty::{PtySink, TerminalBackend};
use std::sync::{Arc, Mutex};

const fn input_mode(mode: SerialInputMode) -> InputMode {
    match mode {
        SerialInputMode::Normal => InputMode::Normal,
        SerialInputMode::LocalEcho => InputMode::LocalEcho,
        SerialInputMode::Readline => InputMode::Readline,
        SerialInputMode::ReadlineHex => InputMode::ReadlineHex,
    }
}

const fn output_mode(mode: SerialOutputMode) -> OutputMode {
    match mode {
        SerialOutputMode::Text => OutputMode::Text,
        SerialOutputMode::Hex => OutputMode::Hexdump,
    }
}

const fn newlines(mode: SerialNewlines) -> NewlineConversion {
    match mode {
        SerialNewlines::Keep => NewlineConversion::None,
        SerialNewlines::Strip => NewlineConversion::Strip,
        SerialNewlines::Cr => NewlineConversion::Cr,
        SerialNewlines::Lf => NewlineConversion::Lf,
        SerialNewlines::CrLf => NewlineConversion::CrLf,
        SerialNewlines::ImplicitCr => NewlineConversion::ImplicitCr,
        SerialNewlines::ImplicitLf => NewlineConversion::ImplicitLf,
    }
}

/// How the profile's port is opened.
fn config(serial: &SerialProfile) -> SerialConfig {
    SerialConfig {
        path: serial.port.clone(),
        baud: serial.baud,
        input: input_mode(serial.input_mode),
        input_newlines: newlines(serial.input_newlines),
        output: output_mode(serial.output_mode),
        output_newlines: newlines(serial.output_newlines),
        timestamps: false,
    }
}

/// A new line editor for the profile's input mode, with its messages translated.
#[must_use]
pub(crate) fn editor(serial: &SerialProfile) -> SharedEditor {
    Arc::new(Mutex::new(
        LineEditor::new(input_mode(serial.input_mode))
            .with_invalid_hex_text(tr("Invalid hex value"))
            .with_port_closed_text(tr("Port closed")),
    ))
}

/// The pane's editor when it still fits the profile, else a new one: a reconnect keeps the
/// text typed but not sent, unless the profile's input mode changed meanwhile.
#[must_use]
pub(crate) fn reuse_editor(serial: &SerialProfile, current: Option<SharedEditor>) -> SharedEditor {
    let wanted = input_mode(serial.input_mode);
    current
        .filter(|editor| editor.lock().is_ok_and(|editor| editor.mode() == wanted))
        .unwrap_or_else(|| editor(serial))
}

/// Opens the profile's port when the pane asks for it. The line editor belongs to the pane, so
/// text typed but not sent survives a reconnect.
#[must_use]
pub(crate) fn connector(serial: &SerialProfile, editor: SharedEditor) -> Connector {
    let serial = serial.clone();
    let config = config(&serial);
    Arc::new(move |_, _, sink: Arc<dyn PtySink>, _: CancelCheck| {
        let (tee, scripts) = crate::login_tee::wrap(&serial.login_scripts, sink.clone());
        if let Ok(mut editor) = editor.lock() {
            // A new session starts on a fresh line, without the old prompt.
            editor.hide_prompt();
        }
        let session = SerialSession::open_with_editor(&config, editor.clone(), tee)
            .map_err(|error| error_text(&error))?;
        sink.output(&service_line(tr("Port opened")));
        let session = Arc::new(session) as Arc<dyn TerminalBackend>;
        if let Some(state) = &scripts {
            crate::login_tee::attach(state, &session);
        }
        Ok(session)
    })
}

/// Whether a serial pane whose session ended retries on its own: with "Reconnect" always,
/// with the default "Auto" unless the session ended cleanly (exit code 0), never with "Keep"
/// or "Close". A pane disconnected by hand never retries; the pane checks that.
#[must_use]
pub(crate) const fn retries(behavior: dt_config::SessionEnd, code: Option<i32>) -> bool {
    match behavior {
        dt_config::SessionEnd::Reconnect => true,
        dt_config::SessionEnd::Auto => !matches!(code, Some(0)),
        dt_config::SessionEnd::Keep | dt_config::SessionEnd::Close => false,
    }
}

/// Pane options for a serial profile, or `None` for other profiles.
#[must_use]
pub(crate) fn options(profile: &Profile) -> Option<PaneOptions> {
    let serial = profile.serial.as_ref()?;
    let editor = editor(serial);
    Some(PaneOptions {
        connector: Some(connector(serial, editor.clone())),
        serial_editor: Some(editor),
        profile_id: Some(profile.id.clone()),
        title: Some(profile.name.clone()),
        fixed_title: profile.disable_dynamic_title,
        clear_on_connect: profile.clear_on_connect,
        reconnectable: true,
        connection: crate::connection_bar::connection(profile),
        ..PaneOptions::default()
    })
}

/// A serial failure in the interface language. The port's own message stays as it is.
pub(crate) fn error_text(error: &dt_mod_serial::SerialError) -> String {
    use dt_mod_serial::SerialError;
    match error {
        SerialError::Open(detail) => tr_with(
            "Could not open the serial port: {detail}",
            &[("detail", detail)],
        ),
        SerialError::Thread(error) => tr_with(
            "Could not start the serial thread: {detail}",
            &[("detail", &error.to_string())],
        ),
        SerialError::InvalidHex(detail) => {
            tr_with("Invalid hex value: {detail}", &[("detail", detail)])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::retries;
    use dt_config::SessionEnd;

    #[test]
    fn retry_rule_follows_the_session_end_setting() {
        // The default retries a lost port, never a clean close.
        assert!(retries(SessionEnd::Auto, None));
        assert!(retries(SessionEnd::Auto, Some(1)));
        assert!(!retries(SessionEnd::Auto, Some(0)));
        assert!(retries(SessionEnd::Reconnect, None));
        assert!(retries(SessionEnd::Reconnect, Some(0)));
        assert!(!retries(SessionEnd::Keep, None));
        assert!(!retries(SessionEnd::Close, None));
    }
}
