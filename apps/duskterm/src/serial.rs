//! Serial profiles: a port per pane, with login scripts, reconnect and restore as Tabby.

use crate::pane::{CancelCheck, Connector, PaneOptions};
use dt_config::{SerialInputMode, SerialNewlines, SerialOutputMode, SerialProfile};
use dt_core::i18n::tr;
use dt_core::profiles::Profile;
use dt_mod_serial::{
    InputMode, LineEditor, NewlineConversion, OutputMode, SerialConfig, SerialSession,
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

/// Opens the profile's port when the pane asks for it. The line editor belongs to the pane, so
/// text typed but not sent survives a reconnect.
#[must_use]
pub(crate) fn connector(serial: &SerialProfile) -> Connector {
    let serial = serial.clone();
    let config = config(&serial);
    let editor = Arc::new(Mutex::new(
        LineEditor::new(config.input).with_invalid_hex_text(tr("Invalid hex value")),
    ));
    Arc::new(move |_, _, sink: Arc<dyn PtySink>, _: CancelCheck| {
        let (sink, scripts) = crate::login_tee::wrap(&serial.login_scripts, sink);
        if let Ok(mut editor) = editor.lock() {
            // A new session starts on a fresh line, without the old prompt.
            editor.hide_prompt();
        }
        let session = SerialSession::open_with_editor(&config, editor.clone(), sink)
            .map_err(|error| error.to_string())?;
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
