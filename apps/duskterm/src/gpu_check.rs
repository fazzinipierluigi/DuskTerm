//! Friendly failure when no graphics driver is usable.

use std::path::PathBuf;
use thiserror::Error;

const HELP: &str = "DuskTerm needs a Vulkan graphics driver. Install your GPU's Vulkan driver \
(for example mesa-vulkan-drivers or vulkan-intel), or the software driver \
(vulkan-swrast or mesa-vulkan-drivers with lavapipe), then start DuskTerm again.";

/// No usable GPU driver was found.
#[derive(Debug, Error)]
#[error("{HELP}")]
pub struct GpuError;

/// Where Vulkan drivers are looked up.
#[derive(Clone, Debug)]
pub struct GpuEnv {
    /// Value of `VK_DRIVER_FILES` or `VK_ICD_FILENAMES`.
    pub explicit: Option<String>,
    pub dirs: Vec<PathBuf>,
}

impl GpuEnv {
    /// Reads the search locations of the Vulkan loader.
    #[must_use]
    pub fn from_process() -> Self {
        let explicit = std::env::var("VK_DRIVER_FILES")
            .or_else(|_| std::env::var("VK_ICD_FILENAMES"))
            .ok()
            .filter(|v| !v.is_empty());
        let mut dirs: Vec<PathBuf> = [
            "/etc/vulkan/icd.d",
            "/usr/share/vulkan/icd.d",
            "/usr/local/share/vulkan/icd.d",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        if let Ok(data_dirs) = std::env::var("XDG_DATA_DIRS") {
            dirs.extend(
                data_dirs
                    .split(':')
                    .filter(|d| !d.is_empty())
                    .map(|d| PathBuf::from(d).join("vulkan/icd.d")),
            );
        }
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".local/share/vulkan/icd.d"));
        }
        Self { explicit, dirs }
    }
}

/// Checks that at least one Vulkan driver manifest exists.
///
/// # Errors
/// Returns [`GpuError`] with instructions if none is found.
pub fn check_env(env: &GpuEnv) -> Result<(), GpuError> {
    let found = if let Some(explicit) = &env.explicit {
        explicit
            .split(':')
            .any(|file| PathBuf::from(file).is_file())
    } else {
        env.dirs.iter().any(|dir| {
            std::fs::read_dir(dir).is_ok_and(|entries| {
                entries
                    .flatten()
                    .any(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            })
        })
    };
    if found { Ok(()) } else { Err(GpuError) }
}

fn vendor_prefixes(vendor: u16) -> &'static [&'static str] {
    match vendor {
        0x8086 => &["intel"],
        0x10de => &["nvidia", "nouveau"],
        0x1002 | 0x1022 => &["radeon", "amd"],
        0x1af4 => &["virtio"],
        _ => &[],
    }
}

/// Picks the driver manifests for the GPUs present, plus the software driver.
///
/// Returns `None` when the loader should keep its default search.
#[must_use]
pub fn select_vulkan_drivers(vendors: &[u16], manifests: &[PathBuf]) -> Option<String> {
    let prefixes: Vec<&str> = vendors
        .iter()
        .flat_map(|vendor| vendor_prefixes(*vendor))
        .copied()
        .collect();
    let name = |path: &PathBuf| {
        path.file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    };
    if !manifests
        .iter()
        .any(|path| prefixes.iter().any(|prefix| name(path).starts_with(prefix)))
    {
        return None;
    }
    let selected: Vec<String> = manifests
        .iter()
        .filter(|path| {
            let file = name(path);
            file.starts_with("lvp") || prefixes.iter().any(|prefix| file.starts_with(prefix))
        })
        .map(|path| path.display().to_string())
        .collect();
    Some(selected.join(":"))
}

fn present_gpu_vendors() -> Vec<u16> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let mut vendors: Vec<u16> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.strip_prefix("card")
                .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
        })
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("device/vendor")).ok())
        .filter_map(|text| u16::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok())
        .collect();
    vendors.sort_unstable();
    vendors.dedup();
    vendors
}

/// Avoids loading Vulkan drivers for hardware that is not installed, which dominates startup.
///
/// Must run before any thread starts. An explicit user setting always wins.
pub fn limit_vulkan_drivers() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let env = GpuEnv::from_process();
    if env.explicit.is_some() {
        return;
    }
    let mut seen = std::collections::HashSet::new();
    let mut manifests = Vec::new();
    for dir in &env.dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect();
        paths.sort();
        for path in paths {
            if path
                .file_name()
                .is_some_and(|name| seen.insert(name.to_owned()))
            {
                manifests.push(path);
            }
        }
    }
    if let Some(files) = select_vulkan_drivers(&present_gpu_vendors(), &manifests) {
        gpui::set_vulkan_driver_files(&files);
    }
}

/// Checks the current process environment.
///
/// # Errors
/// Returns [`GpuError`] on Linux if no driver is installed.
pub fn check() -> Result<(), GpuError> {
    if cfg!(target_os = "linux") {
        check_env(&GpuEnv::from_process())
    } else {
        Ok(())
    }
}

/// Turns GPUI's GPU initialization panic into a clear message and a clean exit.
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied());
        if message.is_some_and(|text| text.contains("Unable to init GPU context")) {
            eprintln!("{HELP}");
            std::process::exit(1);
        }
        default(info);
    }));
}
