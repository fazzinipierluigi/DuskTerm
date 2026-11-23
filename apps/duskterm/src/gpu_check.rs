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
