//! Startup mark hook of the vendored GPUI platform (patch 25). The module is free of platform
//! types, so it is tested here; GPUI itself is outside the workspace and its tests cannot be built.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(dead_code, unreachable_pub)]
#[path = "../../../vendor/gpui/src/platform/startup_marks.rs"]
mod startup_marks;

use startup_marks::{set_startup_mark_hook, startup_mark};
use std::sync::Mutex;

static SEEN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn record(name: &'static str) {
    SEEN.lock().unwrap().push(name);
}

fn other(_name: &'static str) {
    panic!("a second hook replaced the first");
}

/// One test, as the hook is process-wide: marks before the hook are dropped, marks after it reach
/// it in call order, from any thread, and a second hook is refused.
#[test]
fn marks_reach_the_first_hook_in_order() {
    startup_mark("before_hook");
    assert!(set_startup_mark_hook(record));
    assert!(!set_startup_mark_hook(other));
    for name in ["dxgi_factory", "adapters_enumerated", "d3d_device"] {
        startup_mark(name);
    }
    std::thread::spawn(|| startup_mark("system_fonts"))
        .join()
        .unwrap();
    startup_mark("dwrite_factory");
    assert_eq!(
        *SEEN.lock().unwrap(),
        [
            "dxgi_factory",
            "adapters_enumerated",
            "d3d_device",
            "system_fonts",
            "dwrite_factory"
        ]
    );
}
