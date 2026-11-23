//! Startup check for a usable graphics driver.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use duskterm_app::gpu_check::{GpuEnv, check_env, select_vulkan_drivers};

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

fn manifests() -> Vec<std::path::PathBuf> {
    [
        "intel_icd.json",
        "intel_hasvk_icd.json",
        "nouveau_icd.json",
        "nvidia_icd.json",
        "radeon_icd.json",
        "lvp_icd.json",
    ]
    .iter()
    .map(|name| std::path::PathBuf::from("/icd").join(name))
    .collect()
}

#[test]
fn selects_only_drivers_for_present_gpu() {
    let files = select_vulkan_drivers(&[0x8086], &manifests()).unwrap();
    assert_eq!(
        files,
        "/icd/intel_icd.json:/icd/intel_hasvk_icd.json:/icd/lvp_icd.json"
    );
}

#[test]
fn hybrid_gpu_keeps_both_vendors() {
    let files = select_vulkan_drivers(&[0x8086, 0x10de], &manifests()).unwrap();
    for name in ["intel_icd", "nvidia_icd", "nouveau_icd", "lvp_icd"] {
        assert!(files.contains(name), "{files}");
    }
    assert!(!files.contains("radeon"));
}

#[test]
fn unknown_or_missing_gpu_keeps_loader_default() {
    assert_eq!(select_vulkan_drivers(&[], &manifests()), None);
    assert_eq!(select_vulkan_drivers(&[0x1234], &manifests()), None);
    let no_match = vec![std::path::PathBuf::from("/icd/radeon_icd.json")];
    assert_eq!(select_vulkan_drivers(&[0x8086], &no_match), None);
}
