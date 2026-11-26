//! A pane's open output log, shared between the PTY thread that feeds it and the UI thread
//! that flushes it. The first disk error stops the log: the tap removes itself and the UI
//! reports the error once.

use dt_mod_save_output::OutputLog;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub(crate) struct SharedLog {
    log: Mutex<OutputLog>,
    error: Mutex<Option<String>>,
}

impl SharedLog {
    pub(crate) fn new(log: OutputLog) -> Arc<Self> {
        Arc::new(Self {
            log: Mutex::new(log),
            error: Mutex::new(None),
        })
    }

    /// The bridge tap: writes a chunk. Returns false after an error, which removes the tap.
    pub(crate) fn write(&self, bytes: &[u8]) -> bool {
        let (Ok(mut log), Ok(mut error)) = (self.log.lock(), self.error.lock()) else {
            return false;
        };
        if error.is_some() {
            return false;
        }
        match log.write(bytes) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, "output log write failed");
                *error = Some(e.to_string());
                false
            }
        }
    }

    /// Flushes. Returns the error the first time the log is found failed, `None` otherwise.
    pub(crate) fn check(&self) -> Option<String> {
        let failed = self.error.lock().ok()?.take();
        if failed.is_some() {
            return failed;
        }
        let flushed = self.log.lock().ok()?.flush();
        flushed.err().map(|e| e.to_string())
    }

    /// The final flush: the file and the error that cut it short, if any.
    pub(crate) fn finish(&self) -> (PathBuf, Option<String>) {
        let path = self.log.lock().map_or_default(|log| log.path().to_owned());
        let failed = self.error.lock().ok().and_then(|mut e| e.take());
        let flushed = self
            .log
            .lock()
            .ok()
            .and_then(|mut log| log.flush().err())
            .map(|e| e.to_string());
        (path, failed.or(flushed))
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.log.lock().map_or_default(|log| log.path().to_owned())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::SharedLog;
    use crate::bridge::TerminalBridge;
    use dt_mod_save_output::OutputLog;
    use dt_pty::PtySink;
    use dt_term::{Terminal, TerminalConfig};
    use std::io::{self, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    /// Accepts `left` bytes, then fails every write.
    struct Failing {
        left: usize,
        calls: Arc<AtomicUsize>,
    }

    impl Write for Failing {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.left == 0 {
                return Err(io::Error::other("disk full"));
            }
            let n = bytes.len().min(self.left);
            self.left -= n;
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn bridge() -> Arc<TerminalBridge> {
        let terminal = Arc::new(Mutex::new(Terminal::new(TerminalConfig {
            cols: 20,
            rows: 4,
            scrollback: 10,
        })));
        Arc::new(TerminalBridge::new(terminal, || {}))
    }

    /// A disk error removes the tap, is reported once, and later output is not offered again.
    #[test]
    fn a_failing_disk_removes_the_tap_and_reports_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let writer = Failing {
            left: 0,
            calls: calls.clone(),
        };
        let log = OutputLog::with_writer("x.log".into(), Box::new(writer));
        let shared = SharedLog::new(log);
        let bridge = bridge();
        let tap = shared.clone();
        bridge.set_tap(Some(move |bytes: &[u8]| tap.write(bytes)));
        // Enough text to overflow the buffer, so the write reaches the failing disk.
        let chunk = vec![b'a'; 16 * 1024];
        bridge.output(&chunk);
        let after_first = calls.load(Ordering::SeqCst);
        assert!(after_first > 0);
        bridge.output(&chunk);
        bridge.output(&chunk);
        assert_eq!(calls.load(Ordering::SeqCst), after_first);
        assert_eq!(shared.check().as_deref(), Some("disk full"));
        assert_eq!(shared.check(), None);
    }
}
