//! Startup check for a usable graphics driver.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use duskterm_app::gpu_check::{GpuEnv, check_env};

#[test]
fn missing_vulkan_gives_actionable_error() {
    let env = GpuEnv {
        explicit: None,
        dirs: vec!["/nonexistent/vulkan/icd.d".into()],
    };
    let message = check_env(&env).unwrap_err().to_string();
    assert!(message.contains("Vulkan"), "{message}");
    assert!(
        message.contains("mesa") || message.contains("driver"),
        "{message}"
    );
}

#[test]
fn explicit_missing_driver_is_an_error() {
    let env = GpuEnv {
        explicit: Some("/nonexistent/icd.json".to_owned()),
        dirs: Vec::new(),
    };
    assert!(check_env(&env).is_err());
}

#[test]
fn installed_driver_passes() {
    let dir = std::env::temp_dir().join(format!("dt-icd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("test_icd.json"), "{}").unwrap();
    check_env(&GpuEnv {
        explicit: None,
        dirs: vec![dir],
    })
    .unwrap();
}
