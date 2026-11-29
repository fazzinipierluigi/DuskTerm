//! Windows: harness events reach the app through a named pipe, where Unix uses the socket in
//! the user's runtime directory. Only events travel here (`duskterm harness-event`); MCP
//! sessions (`duskterm mcp`) are still Unix only.
//!
//! The pipe is inbound only and keeps the default security of a named pipe: only its creator
//! (this user), administrators and the system may write to it, and remote clients are refused.
//! The app creates its first instance with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so it never joins a
//! pipe someone else created first. The sender connects at identification level only and checks
//! that the process serving the pipe runs as the same user before it writes the payload.

/// The pipe of this user's app: `\\.\pipe\duskterm-mcp-<USERNAME>`.
#[must_use]
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "the pipe exists on Windows only")
)]
pub fn pipe_name() -> String {
    pipe_name_for(std::env::var("USERNAME").ok().as_deref())
}

/// The pipe name for `user`, whose characters other than letters, digits, `-`, `_` and `.`
/// become `_`.
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "the pipe exists on Windows only")
)]
pub(crate) fn pipe_name_for(user: Option<&str>) -> String {
    let user: String = user
        .unwrap_or_default()
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if user.is_empty() {
        r"\\.\pipe\duskterm-mcp".to_owned()
    } else {
        format!(r"\\.\pipe\duskterm-mcp-{user}")
    }
}

#[cfg(windows)]
pub use imp::{PipeListener, poke, send_event_to};

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::fs::File;
    use std::io::{self, Write as _};
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::{
        EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
        OPEN_EXISTING, PIPE_ACCESS_INBOUND, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        WaitNamedPipeW,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// How long a sender waits for a busy pipe, and for the app to read its line.
    const WAIT: Duration = Duration::from_secs(3);
    /// The app's read buffer for one instance.
    const IN_BUFFER: u32 = 64 * 1024;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            // SAFETY: a valid handle this process now owns alone.
            Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
        }
    }

    fn instance(name: &[u16], first: bool) -> io::Result<OwnedHandle> {
        let first = if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        // SAFETY: `name` is NUL-terminated; default security attributes.
        owned(unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND | first,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                0,
                IN_BUFFER,
                0,
                std::ptr::null(),
            )
        })
    }

    /// The app's end: one instance waits for the next sender at a time.
    pub struct PipeListener {
        name: Vec<u16>,
        waiting: OwnedHandle,
    }

    impl PipeListener {
        /// Creates the pipe. Fails when it exists already (another instance of the app, or
        /// someone else's pipe of that name).
        ///
        /// # Errors
        /// When the pipe cannot be created.
        pub fn bind(name: &str) -> io::Result<Self> {
            let name = wide(name);
            let waiting = instance(&name, true)?;
            Ok(Self { name, waiting })
        }

        /// Waits for the next sender and returns its stream to read; a new instance waits for
        /// the one after.
        ///
        /// A sender that already wrote and closed before the wait still counts: its line is
        /// in the pipe, and reading the stream returns it, then the end.
        ///
        /// # Errors
        /// When the wait fails or no new instance can be made.
        pub fn accept(&mut self) -> io::Result<File> {
            // SAFETY: a live pipe instance; synchronous wait.
            let connected =
                unsafe { ConnectNamedPipe(self.waiting.as_raw_handle(), std::ptr::null_mut()) };
            // ERROR_PIPE_CONNECTED: the sender came first. ERROR_NO_DATA: it also left already.
            let error = (connected == 0)
                .then(io::Error::last_os_error)
                .filter(|error| {
                    ![ERROR_PIPE_CONNECTED, ERROR_NO_DATA]
                        .iter()
                        .any(|code| error.raw_os_error() == Some(code.cast_signed()))
                });
            let next = instance(&self.name, false)?;
            let served = std::mem::replace(&mut self.waiting, next);
            match error {
                Some(error) => Err(error),
                None => Ok(File::from(served)),
            }
        }
    }

    /// Connects and drops at once: wakes a listener blocked in [`PipeListener::accept`].
    pub fn poke(name: &str) {
        let _ = open(&wide(name));
    }

    fn open(name: &[u16]) -> io::Result<File> {
        for attempt in 0..2 {
            // SAFETY: `name` is NUL-terminated. The server may only identify, not impersonate.
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    FILE_GENERIC_WRITE,
                    FILE_SHARE_NONE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    std::ptr::null_mut(),
                )
            };
            match owned(handle) {
                Ok(handle) => return Ok(File::from(handle)),
                Err(error)
                    if attempt == 0
                        && error.raw_os_error() == Some(ERROR_PIPE_BUSY.cast_signed()) =>
                {
                    let wait = u32::try_from(WAIT.as_millis()).unwrap_or(u32::MAX);
                    // SAFETY: `name` is NUL-terminated.
                    unsafe { WaitNamedPipeW(name.as_ptr(), wait) };
                }
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the DuskTerm pipe stayed busy",
        ))
    }

    /// The `TOKEN_USER` of `process`, in `u64`s so the struct at its start is aligned.
    fn token_user(process: HANDLE) -> io::Result<Vec<u64>> {
        let mut token = std::ptr::null_mut();
        // SAFETY: a live process handle; the token handle is checked and closed.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = owned(token)?;
        let mut len = 0;
        // SAFETY: a size query with no buffer; it fails and sets `len`.
        unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                std::ptr::null_mut(),
                0,
                &raw mut len,
            )
        };
        let words = usize::try_from(len).unwrap_or(0).div_ceil(8).max(8);
        let mut buffer = vec![0_u64; words];
        let size = u32::try_from(buffer.len() * 8).unwrap_or(u32::MAX);
        // SAFETY: a buffer of `size` bytes.
        let got = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size,
                &raw mut len,
            )
        };
        if got == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(buffer)
    }

    /// Whether the process serving `pipe` runs as this user.
    fn served_by_this_user(pipe: &File) -> io::Result<bool> {
        let mut pid = 0;
        // SAFETY: a live pipe client handle.
        if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &raw mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: plain call; the handle is checked and closed.
        let server = owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })?;
        let theirs = token_user(server.as_raw_handle())?;
        // SAFETY: the pseudo handle of this process needs no closing.
        let ours = token_user(unsafe { GetCurrentProcess() })?;
        // SAFETY: each buffer holds a TOKEN_USER whose SID points inside the same buffer.
        let equal = unsafe {
            let theirs = &*theirs.as_ptr().cast::<TOKEN_USER>();
            let ours = &*ours.as_ptr().cast::<TOKEN_USER>();
            EqualSid(theirs.User.Sid, ours.User.Sid)
        };
        Ok(equal != 0)
    }

    /// Sends one line to the app listening on `name` and returns once it is written, or after
    /// a few seconds at most, so a harness never hangs on its hook.
    ///
    /// # Errors
    /// When nobody listens, the pipe is someone else's, or the write fails or times out.
    pub fn send_event_to(name: &str, line: &str) -> io::Result<()> {
        let mut pipe = open(&wide(name))?;
        if !served_by_this_user(&pipe)? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the DuskTerm pipe is served by another user",
            ));
        }
        let mut bytes = line.as_bytes().to_vec();
        bytes.push(b'\n');
        let (done, written) = std::sync::mpsc::channel();
        // A write blocks while the app's buffer is full; the thread ends with the process.
        std::thread::Builder::new()
            .name("dt-pipe-send".to_owned())
            .spawn(move || {
                let _ = done.send(pipe.write_all(&bytes).and_then(|()| pipe.flush()));
            })?;
        written.recv_timeout(WAIT).unwrap_or_else(|_| {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "DuskTerm did not read the event",
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn pipe_names_are_per_user() {
        assert_eq!(pipe_name_for(Some("gigi")), r"\\.\pipe\duskterm-mcp-gigi");
        // Anything a pipe name or a path could read differently becomes `_`.
        assert_eq!(
            pipe_name_for(Some(r"Ann Lee\..")),
            r"\\.\pipe\duskterm-mcp-Ann_Lee_.."
        );
        assert_eq!(pipe_name_for(None), r"\\.\pipe\duskterm-mcp");
        assert_eq!(pipe_name_for(Some("")), r"\\.\pipe\duskterm-mcp");
    }

    #[cfg(windows)]
    #[test]
    fn a_harness_event_crosses_the_named_pipe() {
        use std::io::BufRead as _;
        let name = format!(r"\\.\pipe\duskterm-test-{}", std::process::id());
        let mut listener = PipeListener::bind(&name).unwrap();
        let second = PipeListener::bind(&name);
        let server = std::thread::spawn(move || {
            let stream = listener.accept().unwrap();
            let mut line = String::new();
            std::io::BufReader::new(stream)
                .read_line(&mut line)
                .unwrap();
            line
        });
        send_event_to(&name, &crate::event_line("codex", Some("7"), "{\"a\":1}")).unwrap();
        let line = server.join().unwrap();
        let event = crate::harness_event(&line).unwrap();
        assert_eq!(event.harness, "codex");
        assert_eq!(event.pane.as_deref(), Some("7"));
        assert_eq!(event.payload, "{\"a\":1}");
        // A second app instance does not take the pipe over.
        assert!(second.is_err());
    }

    #[cfg(windows)]
    #[test]
    fn nobody_listening_is_an_error() {
        let name = format!(r"\\.\pipe\duskterm-none-{}", std::process::id());
        assert!(send_event_to(&name, "{}").is_err());
    }
}
