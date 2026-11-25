//! `DuskTerm` workspaces module: named sets of tabs saved and reopened, as the community plugin
//! `tabby-workspace-manager`. The app writes each set in the session file format.

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};
use std::path::{Path, PathBuf};

pub const SAVE: &str = "workspaces.save";
pub const OPEN: &str = "workspaces.open";
pub const DELETE: &str = "workspaces.delete";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: "workspaces",
    name: "Workspaces",
    description: "Save the open tabs under a name and reopen them later",
    depends_on: &[],
    activation: &[
        Activation::OnCommand(SAVE),
        Activation::OnCommand(OPEN),
        Activation::OnCommand(DELETE),
    ],
    commands: &[
        CommandDecl {
            id: SAVE,
            title: "Workspaces: Save the open tabs",
        },
        CommandDecl {
            id: OPEN,
            title: "Workspaces: Open",
        },
        CommandDecl {
            id: DELETE,
            title: "Workspaces: Delete",
        },
    ],
    default_enabled: true,
    estimated_kib: 8,
};

pub static MODULE: Workspaces = Workspaces;

pub struct Workspaces;

struct Active;

impl Module for Workspaces {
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

/// The file of workspace `name` in `dir`: letters, digits, `-` and `_` kept, other characters
/// as `_`, so a name can never leave the directory. `None` for a name with nothing usable.
#[must_use]
pub fn file_for(dir: &Path, name: &str) -> Option<PathBuf> {
    let slug: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let slug = slug.trim_matches('_');
    (!slug.is_empty()).then(|| dir.join(format!("{slug}.toml")))
}

/// Saved workspaces in `dir` as `(name, file)`, sorted by name.
#[must_use]
pub fn list(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .filter_map(|path| {
            let name = path.file_stem()?.to_string_lossy().replace('_', " ");
            Some((name, path))
        })
        .collect();
    found.sort_by_key(|(name, _)| name.to_lowercase());
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_the_directory() {
        let dir = Path::new("/data/workspaces");
        assert_eq!(
            file_for(dir, "Office day"),
            Some(dir.join("Office_day.toml"))
        );
        assert_eq!(
            file_for(dir, "../../etc/passwd"),
            Some(dir.join("etc_passwd.toml"))
        );
        assert_eq!(file_for(dir, " / "), None);
    }
}
