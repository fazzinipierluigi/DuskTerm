//! Builds the source bundle for the owner's Windows benchmark run.

use anyhow::{Context, bail};
use std::fs;
use std::io::Write;
use std::path::Path;
use zip::write::SimpleFileOptions;

const SOURCE_DIRS: &[&str] = &["spikes/common", "spikes/term-core", "spikes/gui-gpui"];
const SCRIPT: &str = "spikes/windows-bench/run.ps1";
const CHECKLIST: &str = "docs/benchmarks/windows-checklist.md";

fn collect(dir: &Path, root: &Path, files: &mut Vec<String>) -> anyhow::Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            if entry.file_name() != "target" {
                collect(&path, root, files)?;
            }
        } else {
            let relative = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            files.push(relative);
        }
    }
    Ok(())
}

/// Writes the bundle and returns its entry names. Nothing is left at `out` on failure.
///
/// # Errors
/// Returns an error if a required file is missing or the archive cannot be written.
pub fn build_bundle(repo: &Path, out: &Path) -> anyhow::Result<Vec<String>> {
    for required in [SCRIPT, CHECKLIST] {
        if !repo.join(required).is_file() {
            bail!("missing required bundle file: {required}");
        }
    }
    let mut sources = Vec::new();
    for dir in SOURCE_DIRS {
        collect(&repo.join(dir), repo, &mut sources)?;
    }
    let mut entries: Vec<(String, String)> = vec![
        ("run.ps1".to_owned(), SCRIPT.to_owned()),
        ("windows-checklist.md".to_owned(), CHECKLIST.to_owned()),
    ];
    entries.extend(sources.into_iter().map(|path| (path.clone(), path)));

    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    let partial = out.with_extension("partial");
    let mut archive = zip::ZipWriter::new(fs::File::create(&partial)?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, source) in &entries {
        archive.start_file(name.as_str(), options)?;
        let bytes = fs::read(repo.join(source)).with_context(|| format!("reading {source}"))?;
        archive.write_all(&bytes)?;
    }
    archive.finish()?;
    fs::rename(&partial, out)?;
    Ok(entries.into_iter().map(|(name, _)| name).collect())
}
