//! The terminal font: the embedded family, downloaded Nerd Fonts and installed system families.

use dt_config::Config;
use dt_core::selector::SelectorOption;
use dt_fonts::NerdFamily;
use dt_render::FONT_FAMILY;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Selector id of the embedded font.
pub(crate) const INCLUDED: &str = "included";
const NERD: &str = "nerd:";
const SYSTEM: &str = "system:";

/// How long the Nerd Fonts release list is reused before it is fetched again.
const CATALOG_AGE: Duration = Duration::from_hours(24);

/// Release assets whose fonts GPUI already holds.
static REGISTERED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn data_dir() -> PathBuf {
    dt_config::data_dir()
}

/// Makes the configured family and fallback the terminal font, loading a downloaded family's
/// files the first time it is used. A family that cannot be found falls back to the embedded
/// font through GPUI's own fallback.
pub(crate) fn apply(config: &Config, cx: &gpui::App) {
    let family = config.terminal.font_family.as_deref();
    if let Some(name) = family
        && let Some(found) = dt_fonts::installed(&data_dir())
            .into_iter()
            .find(|installed| installed.family == name)
    {
        register(&found, cx);
    }
    dt_render::set_terminal_font(family, config.terminal.fallback_font.as_deref());
}

fn register(found: &dt_fonts::Installed, cx: &gpui::App) {
    let mut registered = REGISTERED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if registered.contains(&found.asset) {
        return;
    }
    let data: Vec<Vec<u8>> = found
        .files
        .iter()
        .filter_map(|path| std::fs::read(path).ok())
        .filter(|bytes| dt_fonts::is_font(bytes))
        .collect();
    match dt_render::register_font_data(cx, data) {
        Ok(()) => registered.push(found.asset.clone()),
        Err(error) => tracing::warn!(%error, asset = %found.asset, "downloaded font rejected"),
    }
}

/// Families that look monospaced by name. GPUI does not report a monospace flag, and loading
/// every installed font to measure it would cost memory.
fn looks_monospaced(name: &str) -> bool {
    let lower = name.to_lowercase();
    [
        "mono",
        "code",
        "console",
        "courier",
        "term",
        "fixed",
        "hack",
        "iosevka",
        "menlo",
        "consolas",
        "inconsolata",
        "monaco",
        "typewriter",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// The font selector: Included, Nerd Fonts and System, as the owner asked on 2026-11-24.
pub(crate) fn options(catalog: &[NerdFamily], system: &[String]) -> Vec<SelectorOption> {
    let installed = dt_fonts::installed(&data_dir());
    let option = |id: String, name: String, group: &str, description: Option<String>, weight| {
        SelectorOption {
            id,
            name,
            group: Some(group.to_owned()),
            description,
            weight,
            ..SelectorOption::default()
        }
    };
    let mut list = vec![option(
        INCLUDED.to_owned(),
        FONT_FAMILY.to_owned(),
        "Included",
        None,
        0,
    )];
    let mut assets: Vec<&str> = catalog.iter().map(|family| family.asset.as_str()).collect();
    for found in &installed {
        if !assets.contains(&found.asset.as_str()) {
            assets.push(&found.asset);
        }
    }
    assets.sort_by_key(|asset| asset.to_lowercase());
    for asset in assets {
        let description = installed
            .iter()
            .find(|found| found.asset == asset)
            .map_or_else(|| "Download".to_owned(), |found| found.family.clone());
        list.push(option(
            format!("{NERD}{asset}"),
            asset.to_owned(),
            "Nerd Fonts",
            Some(description),
            1,
        ));
    }
    let mut names: Vec<&String> = system
        .iter()
        .filter(|name| looks_monospaced(name) && name.as_str() != FONT_FAMILY)
        .filter(|name| installed.iter().all(|found| &found.family != *name))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    for name in names {
        list.push(option(
            format!("{SYSTEM}{name}"),
            name.clone(),
            "System",
            None,
            2,
        ));
    }
    list
}

/// What choosing a selector row asks for.
pub(crate) enum Choice {
    /// Use this family now (`None` is the embedded font).
    Family(Option<String>),
    /// Download this Nerd Fonts family first.
    Download(NerdFamily),
}

pub(crate) fn choice(id: &str) -> Option<Choice> {
    if id == INCLUDED {
        return Some(Choice::Family(None));
    }
    if let Some(name) = id.strip_prefix(SYSTEM) {
        return Some(Choice::Family(Some(name.to_owned())));
    }
    let asset = id.strip_prefix(NERD)?;
    Some(
        dt_fonts::installed(&data_dir())
            .into_iter()
            .find(|found| found.asset == asset)
            .map_or_else(
                || {
                    Choice::Download(NerdFamily {
                        asset: asset.to_owned(),
                    })
                },
                |found| Choice::Family(Some(found.family)),
            ),
    )
}

/// The Nerd Fonts release list: cached for a day, fetched otherwise. Offline, an older cache or
/// nothing. Blocking; run it off the UI thread.
pub(crate) fn catalog() -> Vec<NerdFamily> {
    let dir = data_dir();
    let json = dt_fonts::cached_catalog(&dir, CATALOG_AGE).or_else(|| {
        let fetched = dt_http::Client::new().get_text(
            dt_fonts::RELEASE_API,
            &[("accept", "application/vnd.github+json")],
            8 * 1024 * 1024,
        );
        match fetched {
            Ok(json) => {
                if let Err(error) = dt_fonts::store_catalog(&dir, &json) {
                    tracing::warn!(%error, "cannot cache the Nerd Fonts list");
                }
                Some(json)
            }
            Err(error) => {
                tracing::warn!(%error, "cannot fetch the Nerd Fonts list");
                dt_fonts::cached_catalog(&dir, Duration::MAX)
            }
        }
    });
    json.and_then(|json| dt_fonts::nerd_font_assets_to_families(&json).ok())
        .unwrap_or_default()
}

/// Downloads, checks and installs a family; `progress` holds the percentage. Returns the family
/// name. Blocking; run it off the UI thread.
pub(crate) fn download(family: &NerdFamily, progress: &AtomicU64) -> Result<String, String> {
    let data = dt_http::Client::new()
        .get(
            &family.url(),
            &[],
            dt_fonts::MAX_ZIP_BYTES,
            |read, total| {
                if let Some(total) = total.filter(|total| *total > 0) {
                    progress.store(read * 100 / total, Ordering::Relaxed);
                }
            },
        )
        .map_err(|error| error.to_string())?;
    let fonts = dt_fonts::keep_mono_ttf(&data).map_err(|error| error.to_string())?;
    dt_fonts::install(&dt_fonts::family_dir(&data_dir(), family), &fonts)
        .map_err(|error| error.to_string())
}

/// The label of the Font row.
pub(crate) fn label(config: &Config) -> String {
    config
        .terminal
        .font_family
        .clone()
        .unwrap_or_else(|| FONT_FAMILY.to_owned())
}
