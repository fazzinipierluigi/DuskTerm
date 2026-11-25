//! `DuskTerm` background module: an image behind the terminal text, as the community plugin
//! `tabby-background`. Settings in `[module_settings.background]`: `image` (a file path) and
//! `opacity` (0.0 to 1.0). Cells with their own background color stay opaque.

use dt_module_api::{ActiveModule, CommandOutcome, Module, ModuleContext, ModuleManifest};

pub const ID: &str = "background";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "Background",
    description: "Show an image behind the terminal text",
    depends_on: &[],
    activation: &[],
    commands: &[],
    default_enabled: false,
    estimated_kib: 4,
};

pub static MODULE: Background = Background;

pub struct Background;

struct Active;

impl Module for Background {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::None)
    }
}

/// The default opacity: visible without competing with the text.
pub const DEFAULT_OPACITY: f64 = 0.25;

/// Reads `opacity`, clamped to 0..=1.
#[must_use]
pub fn opacity(value: Option<f64>) -> f32 {
    #[allow(clippy::cast_possible_truncation, reason = "clamped to 0..=1")]
    let opacity = value.unwrap_or(DEFAULT_OPACITY).clamp(0.0, 1.0) as f32;
    opacity
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_is_clamped() {
        assert!((opacity(None) - 0.25).abs() < f32::EPSILON);
        assert!((opacity(Some(3.0)) - 1.0).abs() < f32::EPSILON);
        assert!(opacity(Some(-1.0)).abs() < f32::EPSILON);
    }
}
