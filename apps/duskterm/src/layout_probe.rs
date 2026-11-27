//! Container bounds for the small-window flow (`spikes/baseline/ui_small_ui.sh`): with the
//! `DUSKTERM_TEST_LAYOUT` hook, every probed container of the last frame is written as
//! `name x y width height padding`, one per line, so the flow can check that no text crosses the
//! container's inner padding at its right edge. Without the `test-hooks` feature nothing is
//! added to the element tree.

#[cfg(feature = "test-hooks")]
mod enabled {
    use gpui::{AnyElement, Bounds, IntoElement, Pixels, Styled, canvas};
    use std::sync::Mutex;

    static LINES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

    fn path() -> Option<&'static std::path::PathBuf> {
        static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
        PATH.get_or_init(|| crate::test_hooks::var("DUSKTERM_TEST_LAYOUT").map(Into::into))
            .as_ref()
    }

    /// A new frame: the containers of the last one are forgotten.
    pub(crate) fn frame_start() {
        if let Some(path) = path()
            && let Ok(mut lines) = LINES.lock()
            && !lines.is_empty()
        {
            lines.clear();
            let _ = std::fs::write(path, "");
        }
    }

    /// An element filling its parent that records the parent's bounds under `name`.
    pub(crate) fn probe(name: &'static str, padding: f32) -> Option<AnyElement> {
        path()?;
        Some(
            canvas(
                move |bounds, _, _| record(name, padding, bounds),
                |_, (), _, _| (),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    fn record(name: &str, padding: f32, bounds: Bounds<Pixels>) {
        let Some(path) = path() else { return };
        let Ok(mut lines) = LINES.lock() else { return };
        let same = lines
            .iter()
            .filter(|(key, _)| key.split('#').next() == Some(name))
            .count();
        lines.push((
            format!("{name}#{same}"),
            format!(
                "{} {} {} {} {padding}",
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height)
            ),
        ));
        let mut text = String::new();
        for (key, value) in lines.iter() {
            text.push_str(key);
            text.push(' ');
            text.push_str(value);
            text.push('\n');
        }
        let _ = std::fs::write(path, text);
    }
}

#[cfg(feature = "test-hooks")]
pub(crate) use enabled::{frame_start, probe};

/// A new frame; nothing without the `test-hooks` feature.
#[cfg(not(feature = "test-hooks"))]
#[inline]
pub(crate) const fn frame_start() {}

/// No probe without the `test-hooks` feature.
#[cfg(not(feature = "test-hooks"))]
#[inline]
pub(crate) fn probe(_name: &'static str, _padding: f32) -> Option<gpui::AnyElement> {
    None
}
