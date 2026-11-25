//! File watchers that report writes only.
//!
//! `notify`'s default configuration also reports opening a file. A watcher that reads the file
//! it watches, as the configuration hot reload does, then wakes itself up forever: every read
//! is a new event. One outside read (a `grep`, a backup tool, the Config file page) was enough
//! to start a reload and a full redraw about eight times a second.

use notify::{Config, EventKindMask, RecommendedWatcher};

/// A watcher for creations, removals, renames, writes and close-after-write, never for reads.
pub(crate) fn writes_only<F>(handler: F) -> notify::Result<RecommendedWatcher>
where
    F: notify::EventHandler,
{
    use notify::Watcher as _;
    RecommendedWatcher::new(
        handler,
        Config::default().with_event_kinds(EventKindMask::CORE | EventKindMask::ACCESS_CLOSE),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::writes_only;
    use notify::{RecursiveMode, Watcher as _};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn reading_the_watched_file_sends_no_event() {
        let dir = std::env::temp_dir().join(format!("dt-file-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, "version = 1\n").unwrap();
        let (sender, events) = channel();
        let mut watcher = writes_only(move |event: notify::Result<notify::Event>| {
            let _ = sender.send(event);
        })
        .unwrap();
        watcher.watch(&dir, RecursiveMode::NonRecursive).unwrap();
        std::fs::read(&file).unwrap();
        assert!(events.recv_timeout(Duration::from_millis(300)).is_err());
        std::fs::write(&file, "version = 1\n# edited\n").unwrap();
        assert!(events.recv_timeout(Duration::from_secs(5)).is_ok());
        drop(watcher);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
