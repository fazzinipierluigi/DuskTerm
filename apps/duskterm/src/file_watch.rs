//! File watchers that report writes only.
//!
//! `notify`'s default configuration also reports opening a file. A watcher that reads the file
//! it watches, as the configuration hot reload does, then wakes itself up forever: every read
//! is a new event. One outside read (a `grep`, a backup tool, the Config file page) was enough
//! to start a reload and a full redraw about eight times a second.

use notify::{Config, EventKindMask, RecommendedWatcher};
use std::path::Path;

/// What a file event in the configuration directory changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Change {
    /// The configuration file.
    Config,
    /// A custom UI theme file in `<config dir>/themes`.
    Themes,
}

/// Classifies one event path: the configuration file `config`, a `*.toml` file directly in
/// `themes`, or nothing the app reloads.
pub(crate) fn change_of(path: &Path, config: &Path, themes: &Path) -> Option<Change> {
    if path.parent() == Some(themes) && dt_core::ui_themes::is_theme_file(path) {
        return Some(Change::Themes);
    }
    (path.parent() == config.parent() && path.file_name() == config.file_name())
        .then_some(Change::Config)
}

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

    use super::{Change, change_of, writes_only};
    use notify::{RecursiveMode, Watcher as _};
    use std::path::Path;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    type Events = Receiver<notify::Result<notify::Event>>;

    /// Drops what arrives until `events` stays quiet for 300 ms, for at most 5 s. `FSEvents`
    /// (macOS) can still report the setup writes made just before the watch started: their
    /// event IDs are assigned late, after the stream's starting ID. They are not reads.
    fn settle(events: &Events) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && events.recv_timeout(Duration::from_millis(300)).is_ok() {
        }
    }

    /// Fails with the event when one arrives within 300 ms.
    fn assert_quiet(events: &Events) {
        if let Ok(event) = events.recv_timeout(Duration::from_millis(300)) {
            panic!("unexpected event: {event:?}");
        }
    }

    #[test]
    fn events_are_classified_by_file() {
        let config = Path::new("/c/config.toml");
        let themes = Path::new("/c/themes");
        let change = |path: &str| change_of(Path::new(path), config, themes);
        assert_eq!(change("/c/config.toml"), Some(Change::Config));
        assert_eq!(change("/c/themes/forest.toml"), Some(Change::Themes));
        assert_eq!(change("/c/themes/notes.txt"), None);
        assert_eq!(change("/c/themes/deep/forest.toml"), None);
        assert_eq!(change("/c/themes/config.toml"), Some(Change::Themes));
        assert_eq!(change("/c/session.toml"), None);
        assert_eq!(change("/elsewhere/config.toml"), None);
    }

    /// Loading the themes reads every file of the directory: that must not wake the watcher,
    /// or each reload would start the next one.
    #[test]
    fn loading_the_themes_sends_no_event() {
        let dir = std::env::temp_dir().join(format!("dt-theme-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("forest.toml");
        std::fs::write(&file, "version = 1\nname = \"Forest\"\n").unwrap();
        let (sender, events) = channel();
        let mut watcher = writes_only(move |event: notify::Result<notify::Event>| {
            let _ = sender.send(event);
        })
        .unwrap();
        watcher.watch(&dir, RecursiveMode::NonRecursive).unwrap();
        settle(&events);
        let (themes, errors) = dt_core::ui_themes::load_ui_themes(&dir);
        assert_eq!((themes.len(), errors.len()), (1, 0));
        assert_quiet(&events);
        std::fs::write(
            &file,
            "version = 1\nname = \"Forest\"\nchrome = \"#000000\"\n",
        )
        .unwrap();
        assert!(events.recv_timeout(Duration::from_secs(5)).is_ok());
        drop(watcher);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
        settle(&events);
        std::fs::read(&file).unwrap();
        assert_quiet(&events);
        std::fs::write(&file, "version = 1\n# edited\n").unwrap();
        assert!(events.recv_timeout(Duration::from_secs(5)).is_ok());
        drop(watcher);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
