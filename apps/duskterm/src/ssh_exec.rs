//! Short commands on an SSH exec channel of an open session, beside its terminal: each runs on
//! a thread of its own with its own small runtime, and the channel is closed before that runtime
//! goes, so no channel or remote process stays behind.

use std::sync::Arc;
use std::time::Duration;

use dt_mod_ssh::{SshSession, SshStream};

/// How long closing a channel may take.
pub(crate) const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// Closes an exec channel's stream. Call it inside the runtime the stream was read on: EOF
/// first, then the drop, which queues the channel close from a task it spawns on this runtime.
/// That task is awaited ([`CLOSE_WAIT`] at most) before the runtime goes, or the channel and
/// the remote command would stay open until the connection ends.
pub(crate) async fn close(mut stream: SshStream) {
    use tokio::io::AsyncWriteExt as _;
    let _ = tokio::time::timeout(CLOSE_WAIT, stream.shutdown()).await;
    drop(stream);
    let metrics = tokio::runtime::Handle::current().metrics();
    let until = tokio::time::Instant::now() + CLOSE_WAIT;
    while metrics.num_alive_tasks() > 0 && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    if metrics.num_alive_tasks() > 0 {
        tracing::debug!("an exec channel close is still pending");
    }
}

/// Why [`output`] has no output.
#[cfg_attr(not(any(feature = "tmux", feature = "docker")), allow(dead_code))]
#[derive(Debug)]
pub(crate) enum ExecError {
    /// The channel could not open, or the runtime or thread could not start.
    Failed(String),
    /// No end of output within the time allowed.
    TimedOut,
}

/// Runs `command` on a new exec channel of `session` and returns its output once the command
/// ends, at most `limit` bytes, or [`ExecError::TimedOut`] after `timeout`. Runs on a thread of
/// its own: await the result from the UI.
#[cfg_attr(not(any(feature = "tmux", feature = "docker")), allow(dead_code))]
pub(crate) fn output(
    session: Arc<SshSession>,
    command: String,
    timeout: Duration,
    limit: usize,
) -> futures::channel::oneshot::Receiver<Result<Vec<u8>, ExecError>> {
    let (reply, answer) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name("dt-ssh-exec".to_owned())
        .spawn(move || {
            let _ = reply.send(run(&session, &command, timeout, limit));
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start an exec thread");
    }
    answer
}

fn run(
    session: &SshSession,
    command: &str,
    timeout: Duration,
    limit: usize,
) -> Result<Vec<u8>, ExecError> {
    use tokio::io::AsyncReadExt as _;
    // The runtime comes first: the stream must be dropped inside it.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|error| ExecError::Failed(error.to_string()))?;
    runtime.block_on(async move {
        // One deadline for opening the channel and reading it: a stalled connection cannot
        // hold the thread longer.
        let deadline = tokio::time::Instant::now() + timeout;
        let mut stream = match tokio::time::timeout_at(deadline, session.exec_async(command)).await
        {
            Ok(Ok(stream)) => stream,
            Ok(Err(error)) => return Err(ExecError::Failed(crate::ssh::error_text(&error))),
            Err(_) => return Err(ExecError::TimedOut),
        };
        let mut out = Vec::new();
        let mut chunk = vec![0u8; 4096];
        let result = loop {
            match tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await {
                Ok(Ok(0) | Err(_)) => break Ok(()),
                Ok(Ok(n)) => {
                    let room = limit.saturating_sub(out.len());
                    out.extend_from_slice(&chunk[..n.min(room)]);
                    if out.len() >= limit {
                        break Ok(());
                    }
                }
                Err(_) => break Err(ExecError::TimedOut),
            }
        };
        close(stream).await;
        result.map(|()| out)
    })
}
