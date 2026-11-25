//! The font picker's Nerd Fonts catalog: release asset names to downloadable families, and the
//! monospaced TTF files kept from a downloaded release zip. Network and UI live in the app.

use serde::Deserialize;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

/// The release the catalog reads, through GitHub's public API.
pub const RELEASE_API: &str = "https://api.github.com/repos/ryanoasis/nerd-fonts/releases/latest";

/// Largest zip accepted from a release: the biggest families are about 200 MB.
pub const MAX_ZIP_BYTES: u64 = 512 * 1024 * 1024;

/// Largest single font file kept from a zip.
const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FontError {
    #[error("the release list is not valid: {0}")]
    Release(#[from] serde_json::Error),
    #[error("the download is not a valid zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("reading the download failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("the download has no monospaced Nerd Font files")]
    NoFonts,
}

#[derive(Deserialize)]
struct Release {
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

/// One downloadable family of the release, named as its zip (such as `JetBrainsMono`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NerdFamily {
    pub asset: String,
}

impl NerdFamily {
    /// The release download for this family.
    #[must_use]
    pub fn url(&self) -> String {
        format!(
            "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/{}.zip",
            self.asset
        )
    }
}

/// Families of a release, sorted by name: every `.zip` asset except the font patcher.
///
/// # Errors
/// When `json` is not a GitHub release.
pub fn nerd_font_assets_to_families(json: &str) -> Result<Vec<NerdFamily>, FontError> {
    let release: Release = serde_json::from_str(json)?;
    let mut families: Vec<NerdFamily> = release
        .assets
        .into_iter()
        .filter_map(|asset| {
            let name = asset.name.strip_suffix(".zip")?;
            let safe = !name.is_empty()
                && name != "FontPatcher"
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            safe.then(|| NerdFamily {
                asset: name.to_owned(),
            })
        })
        .collect();
    families.sort_by_key(|family| family.asset.to_lowercase());
    families.dedup();
    Ok(families)
}

/// Whether `data` is a font the renderer can load.
#[must_use]
pub fn is_font(data: &[u8]) -> bool {
    swash::FontRef::from_index(data, 0).is_some()
}

/// The family name stored in a font, preferring the typographic family.
#[must_use]
pub fn family_name(data: &[u8]) -> Option<String> {
    let font = swash::FontRef::from_index(data, 0)?;
    let strings = font.localized_strings();
    [swash::StringId::TypographicFamily, swash::StringId::Family]
        .into_iter()
        .find_map(|id| {
            strings
                .clone()
                .find(|string| string.id() == id)
                .map(|string| string.chars().collect::<String>())
                .filter(|name| !name.trim().is_empty())
        })
}

/// A font file kept from a download, with a plain file name.
#[derive(Debug)]
pub struct FontFile {
    pub name: String,
    pub data: Vec<u8>,
}

/// The `*NerdFontMono-*.ttf` files of a release zip that are real fonts. Paths inside the zip are
/// reduced to their file name, so nothing is written outside the family's directory.
///
/// # Errors
/// When the zip is invalid or holds no such font.
pub fn keep_mono_ttf(zip_bytes: &[u8]) -> Result<Vec<FontFile>, FontError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))?;
    let mut fonts = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        if !entry.is_file() || entry.size() > MAX_FONT_BYTES {
            continue;
        }
        let full = entry.name()?.into_owned();
        let Some(name) = Path::new(&full)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        if !name.contains("NerdFontMono-") || !name.to_ascii_lowercase().ends_with(".ttf") {
            continue;
        }
        let mut data = Vec::new();
        entry.by_ref().take(MAX_FONT_BYTES).read_to_end(&mut data)?;
        if is_font(&data) {
            fonts.push(FontFile { name, data });
        }
    }
    if fonts.is_empty() {
        return Err(FontError::NoFonts);
    }
    fonts.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(fonts)
}

/// Where a downloaded family lives: `<data dir>/fonts/<asset>`.
#[must_use]
pub fn family_dir(data_dir: &Path, family: &NerdFamily) -> PathBuf {
    data_dir.join("fonts").join(&family.asset)
}

/// File naming the family a download installs, so startup needs no font parsing.
const FAMILY_FILE: &str = "family.txt";

/// Writes the kept files of a family, replacing an earlier download, and returns the family
/// name the fonts declare.
///
/// # Errors
/// When the directory or a file cannot be written.
pub fn install(dir: &Path, fonts: &[FontFile]) -> Result<String, FontError> {
    let family = fonts
        .iter()
        .find(|font| font.name.contains("-Regular"))
        .or_else(|| fonts.first())
        .and_then(|font| family_name(&font.data))
        .ok_or(FontError::NoFonts)?;
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::create_dir_all(dir)?;
    for font in fonts {
        std::fs::write(dir.join(&font.name), &font.data)?;
    }
    std::fs::write(dir.join(FAMILY_FILE), &family)?;
    Ok(family)
}

/// A downloaded family: its release asset, the family name its fonts declare, and its files.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Installed {
    pub asset: String,
    pub family: String,
    pub files: Vec<PathBuf>,
}

/// Every downloaded family, sorted by asset name.
#[must_use]
pub fn installed(data_dir: &Path) -> Vec<Installed> {
    let Ok(dirs) = std::fs::read_dir(data_dir.join("fonts")) else {
        return Vec::new();
    };
    let mut families: Vec<Installed> = dirs
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let family = std::fs::read_to_string(dir.join(FAMILY_FILE)).ok()?;
            let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
                .ok()?
                .flatten()
                .map(|file| file.path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("ttf"))
                })
                .collect();
            files.sort();
            Some(Installed {
                asset: entry.file_name().to_string_lossy().into_owned(),
                family: family.trim().to_owned(),
                files,
            })
        })
        .collect();
    families.sort_by(|a, b| a.asset.cmp(&b.asset));
    families
}

/// Deletes a downloaded family.
///
/// # Errors
/// When the directory cannot be removed.
pub fn remove(data_dir: &Path, asset: &str) -> Result<(), FontError> {
    let dir = data_dir.join("fonts").join(asset);
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// The cached release list, if fetched less than `max_age` ago.
#[must_use]
pub fn cached_catalog(data_dir: &Path, max_age: std::time::Duration) -> Option<String> {
    let path = data_dir.join("fonts").join("catalog.json");
    let age = std::fs::metadata(&path)
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()?;
    (age <= max_age).then(|| std::fs::read_to_string(path).ok())?
}

/// Stores the release list for `cached_catalog`.
///
/// # Errors
/// When the file cannot be written.
pub fn store_catalog(data_dir: &Path, json: &str) -> Result<(), FontError> {
    let dir = data_dir.join("fonts");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("catalog.json"), json)?;
    Ok(())
}
