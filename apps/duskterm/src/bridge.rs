//! Connects the PTY reader thread to the terminal and wakes the UI once per frame.

use dt_pty::PtySink;
use dt_render::SharedTerminal;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

type ReplyWriter = Box<dyn Fn(Vec<u8>) + Send + Sync>;
/// Gets a copy of every output chunk, as the output log. Returning false removes it.
#[cfg(feature = "save-output")]
type Tap = Box<dyn FnMut(&[u8]) -> bool + Send>;

/// Shared state between the PTY threads and the UI.
pub struct TerminalBridge {
    terminal: SharedTerminal,
    wake: Box<dyn Fn() + Send + Sync>,
    wake_pending: AtomicBool,
    reply_writer: Mutex<Option<ReplyWriter>>,
    queued_replies: Mutex<Vec<u8>>,
    exit: Mutex<Option<Option<i32>>>,
    #[cfg(feature = "save-output")]
    tap: Mutex<Option<Tap>>,
}

impl TerminalBridge {
    /// Creates a bridge. `wake` runs on the PTY thread and must not block.
    pub fn new(terminal: SharedTerminal, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            terminal,
            wake: Box::new(wake),
            wake_pending: AtomicBool::new(false),
            reply_writer: Mutex::new(None),
            queued_replies: Mutex::new(Vec::new()),
            exit: Mutex::new(None),
            #[cfg(feature = "save-output")]
            tap: Mutex::new(None),
        }
    }

    /// Sets or clears the copy of the output: the pane's log. Costs nothing while `None`.
    #[cfg(feature = "save-output")]
    pub fn set_tap(&self, tap: Option<impl FnMut(&[u8]) -> bool + Send + 'static>) {
        if let Ok(mut slot) = self.tap.lock() {
            *slot = tap.map(|tap| Box::new(tap) as Tap);
        }
    }

    /// Sets where terminal replies go, flushing replies produced before the PTY existed.
    pub fn set_reply_writer(&self, writer: impl Fn(Vec<u8>) + Send + Sync + 'static) {
        let queued = self
            .queued_replies
            .lock()
            .map_or_default(|mut queue| std::mem::take(&mut *queue));
        if !queued.is_empty() {
            writer(queued);
        }
        if let Ok(mut slot) = self.reply_writer.lock() {
            *slot = Some(Box::new(writer));
        }
    }

    /// Call just before reading the terminal for a frame, so later output wakes the next one.
    pub fn begin_frame(&self) {
        self.wake_pending.store(false, Ordering::Release);
    }

    /// Rearms the wake when no frame is being drawn, for example while the window is hidden.
    pub fn watchdog_tick(&self) {
        self.wake_pending.store(false, Ordering::Release);
    }

    /// The child's exit status once it has ended.
    /// Clears the exit status before a new stream starts in the same pane.
    pub fn reset_exit(&self) {
        if let Ok(mut exit) = self.exit.lock() {
            *exit = None;
        }
    }

    pub fn exit_status(&self) -> Option<Option<i32>> {
        self.exit.lock().ok().and_then(|exit| *exit)
    }

    fn request_wake(&self) {
        if !self.wake_pending.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
    }

    fn send_replies(&self, replies: Vec<u8>) {
        if replies.is_empty() {
            return;
        }
        if let Ok(writer) = self.reply_writer.lock()
            && let Some(writer) = writer.as_ref()
        {
            writer(replies);
        } else if let Ok(mut queue) = self.queued_replies.lock() {
            queue.extend_from_slice(&replies);
        }
    }
}

impl PtySink for TerminalBridge {
    fn output(&self, bytes: &[u8]) {
        #[cfg(feature = "bench-telemetry")]
        let mut stage = crate::telemetry::PtyRead::begin(bytes.len());
        #[cfg(feature = "save-output")]
        if let Ok(mut slot) = self.tap.lock()
            && let Some(tap) = slot.as_mut()
            && !tap(bytes)
        {
            *slot = None;
        }
        let replies = match self.terminal.lock() {
            Ok(mut terminal) => {
                #[cfg(feature = "bench-telemetry")]
                stage.locked();
                terminal.feed(bytes);
                #[cfg(feature = "bench-telemetry")]
                stage.parsed();
                if crate::probe::wants_prompt() && terminal.cursor().x > 0 {
                    crate::probe::prompt_output();
                }
                terminal.take_replies()
            }
            Err(_) => Vec::new(),
        };
        crate::probe::mark("first_pty_output");
        crate::probe::output_seen();
        self.send_replies(replies);
        self.request_wake();
        #[cfg(feature = "bench-telemetry")]
        stage.end();
    }

    fn exited(&self, code: Option<i32>) {
        if let Ok(mut exit) = self.exit.lock() {
            *exit = Some(code);
        }
        self.wake_pending.store(false, Ordering::Release);
        self.request_wake();
    }
}
