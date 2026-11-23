//! Shell integration scripts, exercised in real interactive shells.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_pty::{CommandSpec, PtySession, PtySink, SpawnConfig, inject_integration};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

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

    fn exited(&self, _code: Option<i32>) {}
}

impl Recorder {
    fn wait(&self, needle: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut output = self.output.lock().unwrap();
        loop {
            if String::from_utf8_lossy(&output).contains(needle) {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            output = self.changed.wait_timeout(output, left).unwrap().0;
        }
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dt-shell-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("home")).unwrap();
    dir
}

fn has(shell: &str) -> bool {
    let found = std::process::Command::new("sh")
        .args(["-c", &format!("command -v {shell}")])
        .output()
        .is_ok_and(|output| output.status.success());
    if !found {
        println!("skipping: {shell} is not installed");
    }
    found
}

fn start(shell: &str, base: &Path) -> (PtySession, Arc<Recorder>) {
    let spec = inject_integration(
        CommandSpec::new(shell, Vec::<String>::new()),
        &base.join("integration"),
    )
    .unwrap();
    let recorder = Arc::new(Recorder::default());
    let home = base.join("home");
    let config = SpawnConfig {
        cols: 100,
        rows: 30,
        command: Some(spec),
        cwd: Some(home.clone()),
        env: vec![
            ("HOME".to_owned(), home.display().to_string()),
            (
                "XDG_CONFIG_HOME".to_owned(),
                home.join(".config").display().to_string(),
            ),
        ],
    };
    (
        PtySession::spawn(config, recorder.clone()).unwrap(),
        recorder,
    )
}

fn check_markers(shell: &str) {
    let base = temp(shell);
    let (session, recorder) = start(shell, &base);
    assert!(recorder.wait("\x1b]133;A"), "{shell}: no prompt mark");
    assert!(recorder.wait("\x1b]7;file://"), "{shell}: no cwd");
    assert!(recorder.wait("\x1b]133;B"), "{shell}: no input mark");
    session.write(b"false\r".to_vec());
    assert!(recorder.wait("\x1b]133;C"), "{shell}: no output mark");
    assert!(recorder.wait("\x1b]133;D;1"), "{shell}: no exit mark");
    let _ = session.shutdown();
}

#[test]
fn bash_emits_osc_133_and_7() {
    if has("bash") {
        check_markers("bash");
    }
}

#[test]
fn zsh_emits_osc_133_and_7() {
    if has("zsh") {
        check_markers("zsh");
    }
}

#[test]
fn fish_emits_osc_133_and_7() {
    if has("fish") {
        check_markers("fish");
    }
}

#[test]
fn powershell_script_parses() {
    if !has("pwsh") {
        return;
    }
    let base = temp("pwsh");
    let spec = inject_integration(
        CommandSpec::new("pwsh", Vec::<String>::new()),
        &base.join("integration"),
    )
    .unwrap();
    assert!(spec.args.iter().any(|arg| arg.contains("duskterm.ps1")));
    let script = base.join("integration/duskterm.ps1");
    let command = format!(
        "$e=$null;$t=$null;[void][System.Management.Automation.Language.Parser]::ParseFile('{}',[ref]$t,[ref]$e);exit $e.Count",
        script.display()
    );
    let status = std::process::Command::new("pwsh")
        .args(["-NoProfile", "-Command", &command])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn injection_preserves_user_rc() {
    if !has("bash") {
        return;
    }
    let base = temp("rc");
    let rc = base.join("home/.bashrc");
    let content = "echo USER_RC_LOADED\n";
    std::fs::write(&rc, content).unwrap();
    let (session, recorder) = start("bash", &base);
    assert!(recorder.wait("USER_RC_LOADED"));
    assert!(recorder.wait("\x1b]133;A"));
    let _ = session.shutdown();
    assert_eq!(std::fs::read_to_string(rc).unwrap(), content);
}

#[test]
fn unknown_shell_is_unchanged() {
    let base = temp("unknown");
    let spec = CommandSpec::new("/usr/bin/some-repl", ["--flag"]);
    assert_eq!(inject_integration(spec.clone(), &base).unwrap(), spec);
    let with_args = CommandSpec::new("bash", ["-c", "echo hi"]);
    assert_eq!(
        inject_integration(with_args.clone(), &base).unwrap(),
        with_args
    );
}

#[test]
fn bash_prompt_command_with_trailing_semicolon_works() {
    if !has("bash") {
        return;
    }
    let base = temp("semicolon");
    std::fs::write(
        base.join("home/.bashrc"),
        "unset PROMPT_COMMAND\nPROMPT_COMMAND=\"true; \"\n",
    )
    .unwrap();
    let (session, recorder) = start("bash", &base);
    assert!(recorder.wait("\x1b]133;A"), "no prompt mark");
    session.write(b"false\r".to_vec());
    assert!(recorder.wait("\x1b]133;D;1"), "no exit mark");
    assert!(!String::from_utf8_lossy(&recorder.output.lock().unwrap()).contains("syntax error"));
    let _ = session.shutdown();
}
