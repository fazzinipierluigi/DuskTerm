//! Login scripts on a connection's output, as Tabby runs them on SSH, Telnet and serial.

use dt_config::LoginScript;
use dt_core::login_scripts::LoginScriptRunner;
use dt_pty::{PtySink, TerminalBackend};
use std::sync::{Arc, Mutex, Weak};

/// Wraps `sink` so login scripts see the output. `None` when there are no scripts.
pub(crate) fn wrap(
    scripts: &[LoginScript],
    sink: Arc<dyn PtySink>,
) -> (Arc<dyn PtySink>, Option<Arc<Mutex<ScriptState>>>) {
    if scripts.is_empty() {
        return (sink, None);
    }
    let state = Arc::new(Mutex::new(ScriptState {
        runner: LoginScriptRunner::new(scripts),
        writer: None,
        pending: Vec::new(),
    }));
    let tee = Arc::new(ScriptTee {
        inner: sink,
        state: state.clone(),
    }) as Arc<dyn PtySink>;
    (tee, Some(state))
}

/// Login scripts of one connection, and where their text goes once connected.
pub(crate) struct ScriptState {
    runner: LoginScriptRunner,
    /// Weak, so the scripts never keep a closed session alive.
    writer: Option<Weak<dyn TerminalBackend>>,
    /// Text matched before the session was ready.
    pending: Vec<Vec<u8>>,
}

/// Watches SSH output for login script prompts.
struct ScriptTee {
    inner: Arc<dyn PtySink>,
    state: Arc<Mutex<ScriptState>>,
}

impl PtySink for ScriptTee {
    fn output(&self, bytes: &[u8]) {
        self.inner.output(bytes);
        let (sends, writer) = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if state.runner.is_done() {
                return;
            }
            let sends = state.runner.feed(bytes);
            let writer = state.writer.as_ref().and_then(Weak::upgrade);
            if writer.is_none() {
                state.pending.extend(sends);
                return;
            }
            (sends, writer)
        };
        // Written outside the lock, so a slow session cannot block other output.
        if let Some(writer) = writer {
            for text in sends {
                writer.write(text);
            }
        }
    }

    fn exited(&self, code: Option<i32>) {
        self.inner.exited(code);
    }
}

/// Starts the scripts once the session is open: leading scripts, then text matched meanwhile.
pub(crate) fn attach(state: &Arc<Mutex<ScriptState>>, session: &Arc<dyn TerminalBackend>) {
    let sends = {
        let Ok(mut state) = state.lock() else {
            return;
        };
        state.writer = Some(Arc::downgrade(session));
        let mut sends = state.runner.start();
        sends.append(&mut state.pending);
        sends
    };
    for text in sends {
        session.write(text);
    }
}
