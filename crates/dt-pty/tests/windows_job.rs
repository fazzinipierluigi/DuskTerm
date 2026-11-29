//! Windows: a session's process limits apply before the child runs and cover it.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, unsafe_code)]

use dt_pty::{CommandSpec, PriorityClass, ProcessLimits, PtySession, PtySink, SpawnConfig};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::JobObjects::IsProcessInJob;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

#[derive(Default)]
struct Recorder {
    output: Mutex<Vec<u8>>,
    changed: Condvar,
}

impl PtySink for Recorder {
    fn output(&self, bytes: &[u8]) {
        self.output.lock().unwrap().extend_from_slice(bytes);
        self.changed.notify_all();
    }

    fn exited(&self, _: Option<i32>) {
        self.changed.notify_all();
    }
}

/// The cursor position request conhost sends at start (`PSEUDOCONSOLE_INHERIT_CURSOR`). It holds
/// back the child's output until the terminal answers, as the product terminal does.
const CURSOR_REQUEST: &str = "\x1b[6n";

impl Recorder {
    /// Waits until the output holds one of `needles`, and returns the first one found.
    fn wait_any<'a>(&self, needles: &[&'a str]) -> Option<&'a str> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut output = self.output.lock().unwrap();
        loop {
            let text = String::from_utf8_lossy(&output);
            if let Some(found) = needles.iter().find(|needle| text.contains(**needle)) {
                return Some(*found);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            output = self.changed.wait_timeout(output, left).unwrap().0;
        }
    }

    /// Waits for `needle`, answering conhost's cursor position request on the way.
    fn wait_ready(&self, session: &PtySession, needle: &str) -> bool {
        match self.wait_any(&[needle, CURSOR_REQUEST]) {
            Some(found) if found == CURSOR_REQUEST => {
                session.write(b"\x1b[1;1R".to_vec());
                self.wait_any(&[needle]).is_some()
            }
            found => found.is_some(),
        }
    }
}

fn in_a_job(pid: u32) -> bool {
    // SAFETY: plain calls; the handle is checked and closed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        assert!(!process.is_null(), "{}", std::io::Error::last_os_error());
        let mut in_job = 0;
        let asked = IsProcessInJob(process, std::ptr::null_mut(), &raw mut in_job);
        CloseHandle(process);
        assert_ne!(asked, 0, "{}", std::io::Error::last_os_error());
        in_job != 0
    }
}

fn spawn(command: CommandSpec, recorder: &std::sync::Arc<Recorder>) -> PtySession {
    PtySession::spawn(
        SpawnConfig {
            cols: 80,
            rows: 24,
            command: Some(command),
            cwd: None,
            env: Vec::new(),
        },
        recorder.clone(),
    )
    .unwrap()
}

#[test]
fn an_unlimited_child_prints() {
    // The spawn without a hook, as before the suspended start.
    let recorder = std::sync::Arc::new(Recorder::default());
    let session = spawn(CommandSpec::new("cmd.exe", ["/c", "echo ready"]), &recorder);
    assert!(recorder.wait_ready(&session, "ready"));
}

#[test]
fn a_limited_child_runs_inside_its_job() {
    let recorder = std::sync::Arc::new(Recorder::default());
    let mut command = CommandSpec::new("cmd.exe", ["/c", "echo ready && ping -n 4 127.0.0.1 >nul"]);
    command.limits = ProcessLimits {
        priority: PriorityClass::AboveNormal,
        memory_limit_mib: Some(512),
    };
    let session = spawn(command, &recorder);
    // The suspended child was resumed: it runs and prints.
    assert!(recorder.wait_ready(&session, "ready"));
    assert!(in_a_job(session.process_id().unwrap()));
}
