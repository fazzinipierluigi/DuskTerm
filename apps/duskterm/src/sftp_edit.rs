//! Editing a remote file: a private local copy, the user's editor, and an upload on each save.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// How a copy is opened.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Editor {
    /// A terminal editor from `$VISUAL` or `$EDITOR`, run in a new tab.
    Terminal(Vec<String>),
    /// The desktop's default application for the file.
    Desktop,
}

/// `$VISUAL`, then `$EDITOR`, split on spaces as shells do for simple values.
#[must_use]
pub(crate) fn editor(lookup: impl Fn(&str) -> Option<String>) -> Editor {
    ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(lookup)
        .map(|value| {
            value
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .find(|words| !words.is_empty())
        .map_or(Editor::Desktop, Editor::Terminal)
}

/// A new private directory for one edited file, under the user's runtime directory when there
/// is one, so other users cannot read the copy.
///
/// # Errors
/// Fails if the directory cannot be created.
pub(crate) fn private_dir(base: Option<PathBuf>) -> std::io::Result<PathBuf> {
    let base = base
        .unwrap_or_else(std::env::temp_dir)
        .join("duskterm-edit");
    create_private(&base)?;
    let dir = base.join(format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    create_private(&dir)?;
    Ok(dir)
}

fn create_private(dir: &Path) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut, reason = "the mode is set on Unix only"))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
        other => other,
    }
}

/// Remembers what was last uploaded, so editors that save without changes upload nothing.
#[derive(Debug, Default)]
pub(crate) struct Saved(Option<u64>);

impl Saved {
    /// Whether `content` differs from what was last recorded, recording it.
    pub(crate) fn changed(&mut self, content: &[u8]) -> bool {
        let mut hasher = DefaultHasher::new();
        content.hash(&mut hasher);
        let hash = hasher.finish();
        let changed = self.0 != Some(hash);
        self.0 = Some(hash);
        changed
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn visual_wins_over_editor() {
        let env = |name: &str| match name {
            "VISUAL" => Some("code --wait".to_owned()),
            "EDITOR" => Some("vim".to_owned()),
            _ => None,
        };
        assert_eq!(
            editor(env),
            Editor::Terminal(vec!["code".to_owned(), "--wait".to_owned()])
        );
        assert_eq!(
            editor(|name| (name == "EDITOR").then(|| "nano".to_owned())),
            Editor::Terminal(vec!["nano".to_owned()])
        );
        assert_eq!(
            editor(|name| (name == "EDITOR").then(|| "  ".to_owned())),
            Editor::Desktop
        );
        assert_eq!(editor(|_| None), Editor::Desktop);
    }

    #[test]
    #[cfg(unix)]
    fn copies_live_in_private_directories() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("dt-edit-test-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let first = private_dir(Some(base.clone())).unwrap();
        let second = private_dir(Some(base.clone())).unwrap();
        assert_ne!(first, second);
        for dir in [&first, &base.join("duskterm-edit")] {
            let mode = std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", dir.display());
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn unchanged_saves_upload_nothing() {
        let mut saved = Saved::default();
        assert!(saved.changed(b"a"));
        assert!(!saved.changed(b"a"));
        assert!(saved.changed(b"b"));
    }
}
