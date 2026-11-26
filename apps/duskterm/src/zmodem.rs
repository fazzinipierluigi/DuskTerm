//! ZMODEM in terminal panes, as Tabby's: a remote `sz` asks where to save each file, a remote
//! `rz` asks which files to send, progress shows in the pane, and Ctrl+C cancels.
//!
//! A tee on the pane's output finds the first header. From there the bytes go to the transfer
//! instead of the terminal, until the session ends.

use crate::backend::BackendSlot;
use dt_core::i18n::{tr, tr_with};
use dt_mod_zmodem::{Event, OutgoingFile, Receiver, Sender, cancel_sequence, detect_start};
use dt_pty::PtySink;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{App, PathPromptOptions};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, UNIX_EPOCH};

const ZDLE: u8 = 0x18;
/// `**`, ZDLE, `B` and the two digits of the frame type.
const START_LEN: usize = 6;
/// Output sent per lock while streaming a file.
const BURST: usize = 64 * 1024;
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// Bytes held while the user picks files; the remote repeats its request meanwhile.
const MAX_HELD: usize = 64 * 1024;

/// What the pane must ask the user.
pub(crate) enum Request {
    /// Where to save an offered file. Answer with [`Shared::save_to`].
    Save { name: String },
    /// Which files to send. Answer with [`Shared::send_files`].
    Pick,
}

/// One pane's ZMODEM state, shared by the output tee, the pump thread and the pane.
pub(crate) struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    terminal: Arc<dyn PtySink>,
    remote: Weak<BackendSlot>,
    requests: UnboundedSender<Request>,
}

enum State {
    /// `closing`: a received session just ended, so the sender's closing `OO` may follow.
    Idle {
        held: Vec<u8>,
        closing: bool,
    },
    Receiving(Box<Incoming>),
    Picking {
        held: Vec<u8>,
    },
    Sending(Box<Outgoing>),
}

struct Incoming {
    receiver: Receiver,
    file: Option<File>,
    name: String,
    progress: Progress,
}

struct Outgoing {
    sender: Sender,
    files: Vec<(PathBuf, OutgoingFile)>,
    reader: Option<BufReader<File>>,
    progress: Progress,
}

struct Progress {
    done: u64,
    total: Option<u64>,
    shown: Instant,
}

impl Progress {
    fn new(total: Option<u64>) -> Self {
        Self {
            done: 0,
            total,
            shown: Instant::now(),
        }
    }

    fn line(&mut self, label: &str, name: &str, force: bool) -> Option<Vec<u8>> {
        if !force && self.shown.elapsed() < PROGRESS_EVERY {
            return None;
        }
        self.shown = Instant::now();
        let amount = format_size(self.done);
        let text = match self.total {
            Some(total) if total > 0 => {
                format!(
                    "{name}  {}%  {amount}",
                    self.done.saturating_mul(100) / total
                )
            }
            _ => format!("{name}  {amount}"),
        };
        Some(status(Badge::Progress, label, &text, false))
    }
}

/// Output to write once the lock is released.
#[derive(Default)]
struct Writes {
    remote: Vec<u8>,
    terminal: Vec<u8>,
}

#[derive(Clone, Copy)]
enum Badge {
    Info,
    Progress,
    Done,
    Failed,
}

/// A status line in Tabby's style: a colored badge, then the text.
fn status(badge: Badge, label: &str, text: &str, newline: bool) -> Vec<u8> {
    let colors = match badge {
        Badge::Info => "30;44",
        Badge::Progress => "30;43",
        Badge::Done => "30;42",
        Badge::Failed => "30;41",
    };
    let end = if newline { "\r\n" } else { "" };
    let (label, text) = (tr(label), tr(text));
    format!("\r\x1b[K\x1b[{colors}m {label} \x1b[0m {text}{end}").into_bytes()
}

fn format_size(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss, reason = "a display value")]
    let value = bytes as f64;
    if bytes >= 1 << 20 {
        format!("{:.1} MB", value / f64::from(1 << 20))
    } else if bytes >= 1 << 10 {
        format!("{:.1} KB", value / f64::from(1 << 10))
    } else {
        format!("{bytes} B")
    }
}

/// Where an incomplete start header may begin at the end of `data`, so it is held back.
fn partial_start(data: &[u8]) -> usize {
    const PREFIX: &[u8] = b"**\x18B";
    let from = data.len().saturating_sub(START_LEN - 1);
    (from..data.len())
        .find(|&at| {
            let tail = &data[at..];
            tail.len() < START_LEN
                && tail
                    .iter()
                    .zip(PREFIX.iter().chain(b"0"))
                    .all(|(byte, want)| byte == want)
        })
        .unwrap_or(data.len())
}

/// Wraps `terminal` so ZMODEM sessions in its output are handled.
pub(crate) fn wrap(
    terminal: Arc<dyn PtySink>,
    remote: Weak<BackendSlot>,
) -> (Arc<Shared>, Arc<dyn PtySink>, UnboundedReceiver<Request>) {
    let (requests, receiver) = unbounded();
    let shared = Arc::new(Shared {
        state: Mutex::new(State::Idle {
            held: Vec::new(),
            closing: false,
        }),
        wake: Condvar::new(),
        terminal,
        remote,
        requests,
    });
    let tee = Arc::new(Tee {
        shared: shared.clone(),
    }) as Arc<dyn PtySink>;
    (shared, tee, receiver)
}

struct Tee {
    shared: Arc<Shared>,
}

impl PtySink for Tee {
    fn output(&self, bytes: &[u8]) {
        self.shared.on_output(bytes);
    }

    fn exited(&self, code: Option<i32>) {
        self.shared.end_on_exit();
        self.shared.terminal.exited(code);
    }
}

impl Shared {
    fn lock(&self) -> Option<MutexGuard<'_, State>> {
        self.state.lock().ok()
    }

    fn flush(&self, writes: Writes) {
        if !writes.remote.is_empty()
            && let Some(remote) = self.remote.upgrade()
        {
            remote.write(writes.remote);
        }
        if !writes.terminal.is_empty() {
            self.terminal.output(&writes.terminal);
        }
    }

    /// A session is running, so keys must not reach the remote.
    pub(crate) fn is_active(&self) -> bool {
        self.lock()
            .is_some_and(|state| !matches!(*state, State::Idle { .. }))
    }

    fn on_output(self: &Arc<Self>, bytes: &[u8]) {
        let mut writes = Writes::default();
        {
            let Some(mut state) = self.lock() else {
                return;
            };
            match &mut *state {
                State::Idle { held, closing } => {
                    let mut bytes = bytes;
                    if std::mem::take(closing) {
                        let skip = bytes
                            .iter()
                            .take(2)
                            .take_while(|&&byte| byte == b'O')
                            .count();
                        bytes = &bytes[skip..];
                    }
                    // The common case: plain output with no header in sight.
                    if held.is_empty() && !bytes.contains(&ZDLE) && bytes.last() != Some(&b'*') {
                        drop(state);
                        self.terminal.output(bytes);
                        return;
                    }
                    let mut data = std::mem::take(held);
                    data.extend_from_slice(bytes);
                    self.on_idle(&mut state, &data, &mut writes);
                }
                State::Receiving(incoming) => {
                    incoming.receiver.feed(bytes);
                    if Self::drain_receiver(incoming, &self.requests, &mut writes) {
                        let leftover = incoming.receiver.take_leftover();
                        let closing = leftover.is_empty();
                        writes.terminal.extend_from_slice(&leftover);
                        *state = State::Idle {
                            held: Vec::new(),
                            closing,
                        };
                    }
                }
                State::Picking { held } => {
                    if held.len() + bytes.len() <= MAX_HELD {
                        held.extend_from_slice(bytes);
                    }
                }
                State::Sending(outgoing) => {
                    outgoing.sender.feed(bytes);
                    if Self::drain_sender(outgoing, &mut writes) {
                        let leftover = outgoing.sender.take_leftover();
                        writes.terminal.extend_from_slice(&leftover);
                        *state = State::Idle {
                            held: Vec::new(),
                            closing: false,
                        };
                    }
                    self.wake.notify_all();
                }
            }
        }
        self.flush(writes);
    }

    fn on_idle(&self, state: &mut State, data: &[u8], writes: &mut Writes) {
        let Some(at) = detect_start(data) else {
            let keep = partial_start(data);
            writes.terminal.extend_from_slice(&data[..keep]);
            *state = State::Idle {
                held: data[keep..].to_vec(),
                closing: false,
            };
            return;
        };
        writes.terminal.extend_from_slice(&data[..at]);
        if data.len() < at + START_LEN {
            *state = State::Idle {
                held: data[at..].to_vec(),
                closing: false,
            };
            return;
        }
        match &data[at + 4..at + START_LEN] {
            // ZRQINIT: the remote runs `sz` and sends files.
            b"00" => {
                writes.terminal.extend_from_slice(&status(
                    Badge::Info,
                    "ZMODEM",
                    "Session started",
                    true,
                ));
                let mut incoming = Box::new(Incoming {
                    receiver: Receiver::new(),
                    file: None,
                    name: String::new(),
                    progress: Progress::new(None),
                });
                incoming.receiver.feed(&data[at..]);
                if Self::drain_receiver(&mut incoming, &self.requests, writes) {
                    *state = State::Idle {
                        held: Vec::new(),
                        closing: false,
                    };
                } else {
                    *state = State::Receiving(incoming);
                }
            }
            // ZRINIT: the remote runs `rz` and waits for files.
            b"01" => {
                writes.terminal.extend_from_slice(&status(
                    Badge::Info,
                    "ZMODEM",
                    "Choose the files to send",
                    true,
                ));
                let _ = self.requests.unbounded_send(Request::Pick);
                *state = State::Picking {
                    held: data[at..].to_vec(),
                };
            }
            _ => {
                writes.terminal.extend_from_slice(&data[at..]);
                *state = State::Idle {
                    held: Vec::new(),
                    closing: false,
                };
            }
        }
    }

    /// Handles receiver events. True when the session ended.
    fn drain_receiver(
        incoming: &mut Incoming,
        requests: &UnboundedSender<Request>,
        writes: &mut Writes,
    ) -> bool {
        let mut ended = false;
        while let Some(event) = incoming.receiver.next_event() {
            match event {
                Event::Offer { name, size } => {
                    if let Some(safe) = dt_mod_zmodem::safe_file_name(&name).map(str::to_owned) {
                        incoming.name = safe.clone();
                        incoming.progress = Progress::new(size);
                        writes.terminal.extend_from_slice(&status(
                            Badge::Info,
                            "Offered",
                            &safe,
                            true,
                        ));
                        // Answered by `save_to` once the user picks a place.
                        let _ = requests.unbounded_send(Request::Save { name: safe.clone() });
                        incoming.name = safe;
                        continue;
                    }
                    writes.terminal.extend_from_slice(&status(
                        Badge::Failed,
                        "Rejected",
                        &name,
                        true,
                    ));
                    incoming.receiver.skip();
                }
                Event::Data(data) => {
                    let failed = incoming
                        .file
                        .as_mut()
                        .is_some_and(|file| file.write_all(&data).is_err());
                    if failed {
                        writes.terminal.extend_from_slice(&status(
                            Badge::Failed,
                            "Failed",
                            &tr_with("{name}: cannot write the file", &[("name", &incoming.name)]),
                            true,
                        ));
                        incoming.receiver.cancel();
                        incoming.file = None;
                    } else {
                        incoming.progress.done += data.len() as u64;
                        if let Some(line) =
                            incoming.progress.line("Receiving", &incoming.name, false)
                        {
                            writes.terminal.extend_from_slice(&line);
                        }
                    }
                }
                Event::FileDone => {
                    if let Some(file) = incoming.file.take() {
                        let _ = file.sync_all();
                    }
                    let text =
                        format!("{}  {}", incoming.name, format_size(incoming.progress.done));
                    writes.terminal.extend_from_slice(&status(
                        Badge::Done,
                        "Received",
                        &text,
                        true,
                    ));
                }
                Event::Finished => ended = true,
                Event::Cancelled => {
                    incoming.file = None;
                    writes.terminal.extend_from_slice(&status(
                        Badge::Failed,
                        "ZMODEM",
                        "Cancelled",
                        true,
                    ));
                    ended = true;
                }
                _ => {}
            }
        }
        writes
            .remote
            .extend_from_slice(&incoming.receiver.take_output());
        ended
    }

    /// Saves the offered file at `path`, or skips it when `None`.
    pub(crate) fn save_to(&self, path: Option<PathBuf>) {
        let mut writes = Writes::default();
        {
            let Some(mut state) = self.lock() else {
                return;
            };
            let State::Receiving(incoming) = &mut *state else {
                return;
            };
            match path.map(|path| File::create(&path)) {
                Some(Ok(file)) => {
                    incoming.file = Some(file);
                    incoming.receiver.accept(0);
                    if let Some(line) = incoming.progress.line("Receiving", &incoming.name, true) {
                        writes.terminal.extend_from_slice(&line);
                    }
                }
                Some(Err(error)) => {
                    let text = format!("{}: {error}", incoming.name);
                    writes.terminal.extend_from_slice(&status(
                        Badge::Failed,
                        "Failed",
                        &text,
                        true,
                    ));
                    incoming.receiver.skip();
                }
                None => {
                    writes.terminal.extend_from_slice(&status(
                        Badge::Failed,
                        "Skipped",
                        &incoming.name,
                        true,
                    ));
                    incoming.receiver.skip();
                }
            }
            writes
                .remote
                .extend_from_slice(&incoming.receiver.take_output());
        }
        self.flush(writes);
    }

    /// Sends `paths` to the remote `rz`, or cancels when `None`.
    pub(crate) fn send_files(self: &Arc<Self>, paths: Option<Vec<PathBuf>>) {
        let mut writes = Writes::default();
        let mut pump = false;
        {
            let Some(mut state) = self.lock() else {
                return;
            };
            let State::Picking { held } = &mut *state else {
                return;
            };
            let files: Vec<(PathBuf, OutgoingFile)> = paths
                .unwrap_or_default()
                .into_iter()
                .filter_map(|path| {
                    let meta = std::fs::metadata(&path)
                        .ok()
                        .filter(std::fs::Metadata::is_file)?;
                    let name = path.file_name()?.to_string_lossy().into_owned();
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                        .map_or(0, |since| since.as_secs());
                    let file = OutgoingFile {
                        name,
                        size: meta.len(),
                        modified,
                    };
                    Some((path, file))
                })
                .collect();
            if files.is_empty() {
                writes.remote.extend_from_slice(&cancel_sequence());
                writes.terminal.extend_from_slice(&status(
                    Badge::Failed,
                    "ZMODEM",
                    "Cancelled",
                    true,
                ));
                *state = State::Idle {
                    held: Vec::new(),
                    closing: false,
                };
            } else {
                let held = std::mem::take(held);
                let mut outgoing = Box::new(Outgoing {
                    sender: Sender::new(files.iter().map(|(_, file)| file.clone()).collect()),
                    files,
                    reader: None,
                    progress: Progress::new(None),
                });
                outgoing.sender.feed(&held);
                if Self::drain_sender(&mut outgoing, &mut writes) {
                    *state = State::Idle {
                        held: Vec::new(),
                        closing: false,
                    };
                } else {
                    *state = State::Sending(outgoing);
                    pump = true;
                }
            }
        }
        self.flush(writes);
        if pump {
            let shared = self.clone();
            let spawned = std::thread::Builder::new()
                .name("dt-zmodem".into())
                .spawn(move || shared.pump());
            if spawned.is_err() {
                self.cancel();
            }
        }
    }

    /// Streams file data while the sender wants it.
    fn pump(&self) {
        loop {
            let mut writes = Writes::default();
            {
                let Some(mut state) = self.lock() else {
                    return;
                };
                let State::Sending(outgoing) = &mut *state else {
                    return;
                };
                if outgoing.sender.wants_data().is_none() || outgoing.reader.is_none() {
                    // Woken by acknowledgements; the timeout rechecks a session that ended.
                    let _ = self.wake.wait_timeout(state, Duration::from_secs(1));
                    continue;
                }
                let ended = Self::fill(outgoing, &mut writes);
                if ended {
                    let leftover = outgoing.sender.take_leftover();
                    writes.terminal.extend_from_slice(&leftover);
                    *state = State::Idle {
                        held: Vec::new(),
                        closing: false,
                    };
                }
            }
            self.flush(writes);
        }
    }

    /// Pushes up to one burst of file data. True when the session ended.
    fn fill(outgoing: &mut Outgoing, writes: &mut Writes) -> bool {
        let mut buffer = [0; dt_mod_zmodem::CHUNK];
        while writes.remote.len() < BURST {
            let Some(want) = outgoing.sender.wants_data() else {
                break;
            };
            let Some(reader) = outgoing.reader.as_mut() else {
                break;
            };
            let Ok(read) = reader.read(&mut buffer[..want]) else {
                outgoing.sender.cancel();
                break;
            };
            let total = outgoing.progress.total.unwrap_or(0);
            let done = outgoing.progress.done + read as u64;
            outgoing
                .sender
                .push_data(&buffer[..read], read == 0 || done >= total);
            outgoing.progress.done = done;
            writes
                .remote
                .extend_from_slice(&outgoing.sender.take_output());
        }
        let name = outgoing
            .files
            .get(outgoing.sender.current())
            .map_or_else(String::new, |(_, file)| file.name.clone());
        if let Some(line) = outgoing.progress.line("Sending", &name, false) {
            writes.terminal.extend_from_slice(&line);
        }
        Self::drain_sender(outgoing, writes)
    }

    /// Handles sender events. True when the session ended.
    fn drain_sender(outgoing: &mut Outgoing, writes: &mut Writes) -> bool {
        let mut ended = false;
        while let Some(event) = outgoing.sender.next_event() {
            match event {
                Event::Seek { index, offset } => {
                    let Some((path, file)) = outgoing.files.get(index) else {
                        continue;
                    };
                    let opened = File::open(path).and_then(|mut source| {
                        source.seek(SeekFrom::Start(offset))?;
                        Ok(source)
                    });
                    if let Ok(source) = opened {
                        outgoing.reader = Some(BufReader::with_capacity(BURST, source));
                        outgoing.progress = Progress::new(Some(file.size));
                        outgoing.progress.done = offset;
                    } else {
                        let text = tr_with("{name}: cannot read the file", &[("name", &file.name)]);
                        writes.terminal.extend_from_slice(&status(
                            Badge::Failed,
                            "Failed",
                            &text,
                            true,
                        ));
                        outgoing.sender.cancel();
                    }
                }
                Event::FileDone | Event::Skipped => {
                    let index = outgoing.sender.current().saturating_sub(1);
                    let name = outgoing
                        .files
                        .get(index)
                        .map_or_else(String::new, |(_, file)| file.name.clone());
                    let (badge, label) = if event == Event::FileDone {
                        (Badge::Done, "Sent")
                    } else {
                        (Badge::Failed, "Skipped")
                    };
                    writes
                        .terminal
                        .extend_from_slice(&status(badge, label, &name, true));
                    outgoing.reader = None;
                }
                Event::Finished => ended = true,
                Event::Cancelled => {
                    writes.terminal.extend_from_slice(&status(
                        Badge::Failed,
                        "ZMODEM",
                        "Cancelled",
                        true,
                    ));
                    ended = true;
                }
                _ => {}
            }
        }
        writes
            .remote
            .extend_from_slice(&outgoing.sender.take_output());
        ended
    }

    /// Cancels the running session, as Ctrl+C does in Tabby.
    pub(crate) fn cancel(&self) {
        let mut writes = Writes::default();
        {
            let Some(mut state) = self.lock() else {
                return;
            };
            match &mut *state {
                State::Idle { .. } => return,
                State::Receiving(incoming) => {
                    incoming.receiver.cancel();
                    writes
                        .remote
                        .extend_from_slice(&incoming.receiver.take_output());
                }
                State::Sending(outgoing) => {
                    outgoing.sender.cancel();
                    writes
                        .remote
                        .extend_from_slice(&outgoing.sender.take_output());
                }
                State::Picking { .. } => writes.remote.extend_from_slice(&cancel_sequence()),
            }
            writes
                .terminal
                .extend_from_slice(&status(Badge::Failed, "ZMODEM", "Cancelled", true));
            *state = State::Idle {
                held: Vec::new(),
                closing: false,
            };
            self.wake.notify_all();
        }
        self.flush(writes);
    }

    /// The connection closed: a running session cannot continue.
    fn end_on_exit(&self) {
        if let Some(mut state) = self.lock()
            && !matches!(*state, State::Idle { .. })
        {
            *state = State::Idle {
                held: Vec::new(),
                closing: false,
            };
            self.wake.notify_all();
        }
    }
}

/// The test hook of the file pickers, as in the SFTP panel.
fn test_pick() -> Option<PathBuf> {
    crate::test_hooks::var("DUSKTERM_TEST_PICK").map(PathBuf::from)
}

/// Where offered files are suggested: the Downloads folder, else home.
fn download_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads } else { home }
}

/// Answers the tee's requests with the desktop's file dialogs.
pub(crate) fn watch<T: 'static>(
    mut requests: UnboundedReceiver<Request>,
    shared: Arc<Shared>,
    cx: &mut gpui::Context<T>,
) {
    cx.spawn(async move |_, cx| {
        while let Some(request) = requests.next().await {
            match request {
                Request::Save { name } => {
                    let target = if let Some(pick) = test_pick() {
                        Some(pick.join(&name))
                    } else {
                        let dir = download_dir();
                        match cx.update(|cx: &mut App| cx.prompt_for_new_path(&dir, Some(&name))) {
                            Ok(answer) => answer.await.ok().and_then(Result::ok).flatten(),
                            Err(_) => None,
                        }
                    };
                    shared.save_to(target);
                }
                Request::Pick => {
                    let picked = if let Some(pick) = test_pick() {
                        std::fs::read_dir(pick.join("up")).ok().map(|entries| {
                            let mut paths: Vec<PathBuf> = entries
                                .filter_map(|entry| entry.ok().map(|e| e.path()))
                                .collect();
                            paths.sort();
                            paths
                        })
                    } else {
                        let options = PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: true,
                            prompt: Some("Send".into()),
                        };
                        match cx.update(|cx: &mut App| cx.prompt_for_paths(options)) {
                            Ok(answer) => answer.await.ok().and_then(Result::ok).flatten(),
                            Err(_) => None,
                        }
                    };
                    shared.send_files(picked);
                }
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use dt_mod_zmodem::{FrameType, Header, encode_hex_header};
    use dt_pty::TerminalBackend;

    #[derive(Default)]
    struct Collect(Mutex<Vec<u8>>);

    impl Collect {
        fn take(&self) -> Vec<u8> {
            self.0
                .lock()
                .map_or_else(|_| Vec::new(), |mut bytes| std::mem::take(&mut *bytes))
        }
    }

    impl PtySink for Collect {
        fn output(&self, bytes: &[u8]) {
            if let Ok(mut all) = self.0.lock() {
                all.extend_from_slice(bytes);
            }
        }

        fn exited(&self, _: Option<i32>) {}
    }

    impl TerminalBackend for Collect {
        fn write(&self, bytes: Vec<u8>) {
            self.output(&bytes);
        }

        fn resize(&self, _: u16, _: u16) {}
    }

    struct Rig {
        terminal: Arc<Collect>,
        remote: Arc<Collect>,
        _slot: Arc<BackendSlot>,
        shared: Arc<Shared>,
        tee: Arc<dyn PtySink>,
        requests: UnboundedReceiver<Request>,
    }

    fn rig() -> Rig {
        let terminal = Arc::new(Collect::default());
        let remote = Arc::new(Collect::default());
        let slot = Arc::new(BackendSlot::default());
        slot.attach(remote.clone());
        let (shared, tee, requests) = wrap(terminal.clone(), Arc::downgrade(&slot));
        Rig {
            terminal,
            remote,
            _slot: slot,
            shared,
            tee,
            requests,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dt-zm-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).ok();
        dir
    }

    fn data() -> Vec<u8> {
        (0..=255u8).cycle().take(300_000).collect()
    }

    #[test]
    fn plain_output_passes_through_unchanged() {
        let rig = rig();
        rig.tee.output(b"hello ** world\r\n");
        rig.tee.output(b"a*");
        rig.tee.output(b"*b");
        assert_eq!(rig.terminal.take(), b"hello ** world\r\na**b");
        assert!(!rig.shared.is_active());
    }

    #[test]
    fn remote_sz_saves_the_file_and_hands_back_the_prompt() {
        let mut rig = rig();
        let dir = scratch("recv");
        let mut remote = Sender::new(vec![OutgoingFile {
            name: "../a.bin".to_owned(),
            size: 300_000,
            modified: 0,
        }]);
        let request = Header {
            frame: FrameType::ZRQInit,
            data: [0; 4],
        };
        let mut first = b"$ sz a.bin\r\nrz\r".to_vec();
        first.extend_from_slice(&encode_hex_header(&request));
        rig.tee.output(&first);
        assert!(rig.shared.is_active());
        let content = data();
        let mut at = 0;
        for _ in 0..10_000 {
            remote.feed(&rig.remote.take());
            while let Some(event) = remote.next_event() {
                if let Event::Seek { offset, .. } = event {
                    at = usize::try_from(offset).unwrap_or(0);
                }
            }
            while let Some(want) = remote.wants_data() {
                let end = (at + want).min(content.len());
                remote.push_data(&content[at..end], end == content.len());
                at = end;
            }
            let mut out = remote.take_output();
            if remote.is_done() {
                out.extend_from_slice(b"$ ");
            }
            rig.tee.output(&out);
            if let Ok(Request::Save { name }) = rig.requests.try_recv() {
                assert_eq!(name, "a.bin");
                rig.shared.save_to(Some(dir.join(&name)));
            }
            if remote.is_done() && !rig.shared.is_active() {
                break;
            }
        }
        assert!(!rig.shared.is_active());
        assert_eq!(std::fs::read(dir.join("a.bin")).ok(), Some(content));
        let shown = String::from_utf8_lossy(&rig.terminal.take()).into_owned();
        assert!(shown.starts_with("$ sz a.bin\r\nrz\r"), "{shown:?}");
        assert!(shown.contains("Received"), "{shown:?}");
        assert!(
            shown.ends_with("Received \x1b[0m a.bin  293.0 KB\r\n$ "),
            "{shown:?}"
        );
        assert!(
            !shown.contains('\u{18}'),
            "protocol bytes reached the terminal"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remote_rz_receives_the_picked_files() {
        let mut rig = rig();
        let dir = scratch("send");
        let path = dir.join("up.bin");
        std::fs::write(&path, data()).ok();
        let mut remote = Receiver::new();
        let mut first = b"$ rz\r\n".to_vec();
        first.extend_from_slice(&remote.take_output());
        rig.tee.output(&first);
        assert!(matches!(rig.requests.try_recv(), Ok(Request::Pick)));
        rig.shared.send_files(Some(vec![path]));
        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            remote.feed(&rig.remote.take());
            while let Some(event) = remote.next_event() {
                match event {
                    Event::Offer { .. } => remote.accept(0),
                    Event::Data(bytes) => received.extend_from_slice(&bytes),
                    _ => {}
                }
            }
            let mut answer = remote.take_output();
            if remote.is_done() {
                answer.extend_from_slice(b"$ ");
            }
            rig.tee.output(&answer);
            if remote.is_done() && !rig.shared.is_active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(received, data());
        assert!(!rig.shared.is_active());
        let shown = String::from_utf8_lossy(&rig.terminal.take()).into_owned();
        assert!(shown.contains("Sent"), "{shown:?}");
        assert!(shown.ends_with("$ "), "{shown:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cancel_ends_the_session_and_tells_the_remote() {
        let rig = rig();
        let mut first = b"rz\r".to_vec();
        first.extend_from_slice(&encode_hex_header(&Header {
            frame: FrameType::ZRQInit,
            data: [0; 4],
        }));
        rig.tee.output(&first);
        assert!(rig.shared.is_active());
        rig.remote.take();
        rig.shared.cancel();
        assert!(!rig.shared.is_active());
        assert!(rig.remote.take().starts_with(&[0x18; 5]));
        rig.tee.output(b"$ ");
        assert!(String::from_utf8_lossy(&rig.terminal.take()).ends_with("$ "));
    }
}
