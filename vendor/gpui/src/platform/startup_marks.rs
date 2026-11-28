//! Patch 25 of `vendor/gpui/DUSKTERM-PATCHES.md`: startup phase marks from inside the platform
//! (the Windows `DirectX` devices and `DirectWrite` text system), sent to a hook the app installs
//! before `Application::new`. GPUI depends on no `dt-*` crate, so the app passes its probe as a
//! plain function pointer. Without a hook a mark is one `OnceLock` read. The module is free of
//! platform types, so its tests run on every platform (`apps/duskterm/tests/startup_marks.rs`
//! includes this file).

use std::sync::OnceLock;

static HOOK: OnceLock<fn(&'static str)> = OnceLock::new();

/// Sends GPUI's startup marks to `hook`, which may be called from any thread. Returns false when a
/// hook was already set (the first one stays).
pub fn set_startup_mark_hook(hook: fn(&'static str)) -> bool {
    HOOK.set(hook).is_ok()
}

/// Records the startup phase `name` with the app's hook, if any.
#[inline]
pub(crate) fn startup_mark(name: &'static str) {
    if let Some(hook) = HOOK.get() {
        hook(name);
    }
}
