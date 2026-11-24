//! Local append-only log of every tool call.

use crate::redact::Redactor;
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

/// One tool call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuditEntry {
    pub tool: String,
    pub pane: Option<String>,
    pub host: Option<String>,
    pub decision: String,
    pub detail: String,
}

#[derive(Serialize)]
struct Line<'a> {
    time: u64,
    tool: &'a str,
    pane: Option<&'a str>,
    host: Option<&'a str>,
    decision: &'a str,
    detail: String,
}

/// Writes redacted JSON lines to a private file.
pub struct AuditLog {
    file: File,
    redactor: Redactor,
}

impl AuditLog {
    /// Opens the log for appending, creating it with private permissions.
    ///
    /// # Errors
    /// Returns an error if the file cannot be opened.
    pub fn open(path: &Path, redactor: Redactor) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        Ok(Self {
            file: options.open(path)?,
            redactor,
        })
    }

    /// Appends one entry. JSON escaping keeps it on a single line.
    ///
    /// # Errors
    /// Returns an error if the entry cannot be written.
    pub fn record(&mut self, entry: &AuditEntry) -> std::io::Result<()> {
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let line = Line {
            time,
            tool: &entry.tool,
            pane: entry.pane.as_deref(),
            host: entry.host.as_deref(),
            decision: &entry.decision,
            detail: self.redactor.redact(&entry.detail),
        };
        let mut text = serde_json::to_vec(&line)?;
        text.push(b'\n');
        self.file.write_all(&text)?;
        self.file.flush()
    }
}
