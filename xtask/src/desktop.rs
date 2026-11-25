//! Installs the Linux desktop entry and icons for the current user, so the desktop shows
//! `DuskTerm`'s icon for windows with the `duskterm` app id.

use anyhow::Context;
use std::path::{Path, PathBuf};

/// Copies `packaging/linux` into `data_home` (usually `~/.local/share`), pointing the entry's
/// `Exec` at `binary`. Returns the files written.
///
/// # Errors
/// When a file cannot be read or written.
pub fn install(repo: &Path, data_home: &Path, binary: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let source = repo.join("packaging/linux");
    let mut written = Vec::new();
    let entry = std::fs::read_to_string(source.join("duskterm.desktop"))
        .context("reading packaging/linux/duskterm.desktop")?;
    let exec = format!("Exec={}", binary.display());
    let entry: String = entry
        .lines()
        .map(|line| {
            if line.starts_with("Exec=") {
                exec.as_str()
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let applications = data_home.join("applications");
    std::fs::create_dir_all(&applications)?;
    let target = applications.join("duskterm.desktop");
    std::fs::write(&target, entry)?;
    written.push(target);
    let icons = source.join("icons/hicolor");
    for size in std::fs::read_dir(&icons)? {
        let size = size?.file_name();
        let from = icons.join(&size).join("apps/duskterm.png");
        if !from.exists() {
            continue;
        }
        let dir = data_home.join("icons/hicolor").join(&size).join("apps");
        std::fs::create_dir_all(&dir)?;
        let to = dir.join("duskterm.png");
        std::fs::copy(&from, &to).with_context(|| format!("copying {}", from.display()))?;
        written.push(to);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn installs_entry_and_every_icon_size() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let home = std::env::temp_dir().join(format!("dt-desktop-{}", std::process::id()));
        let written = install(repo, &home, Path::new("/opt/duskterm/duskterm")).unwrap();
        let entry = std::fs::read_to_string(home.join("applications/duskterm.desktop")).unwrap();
        assert!(entry.contains("Exec=/opt/duskterm/duskterm\n"));
        assert!(entry.contains("Icon=duskterm\n"));
        assert!(
            home.join("icons/hicolor/256x256/apps/duskterm.png")
                .exists()
        );
        assert_eq!(written.len(), 8);
        std::fs::remove_dir_all(home).unwrap();
    }
}
