//! Terminal color schemes.

use crate::schemes_data::COMMUNITY_SCHEMES;
use crate::theme::Theme;
use std::sync::OnceLock;

/// A terminal color scheme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scheme {
    pub name: &'static str,
    pub foreground: u32,
    pub background: u32,
    pub cursor: u32,
    pub ansi: [u32; 16],
}

const fn dusk() -> Scheme {
    let theme = Theme::dusk();
    Scheme {
        name: "Dusk",
        foreground: theme.foreground,
        background: theme.background,
        cursor: theme.cursor,
        ansi: theme.ansi,
    }
}

/// Tabby's own default schemes (`DefaultColorSchemes`, MIT), listed before the community ones.
#[allow(clippy::unreadable_literal, reason = "color table")]
const TABBY_DEFAULTS: [Scheme; 2] = [
    Scheme {
        name: "Tabby Default",
        foreground: 0xcacaca,
        background: 0x171717,
        cursor: 0xbbbbbb,
        ansi: [
            0x000000, 0xff615a, 0xb1e969, 0xebd99c, 0x5da9f6, 0xe86aff, 0x82fff7, 0xdedacf,
            0x313131, 0xf58c80, 0xddf88f, 0xeee5b2, 0xa5c7ff, 0xddaaff, 0xb7fff9, 0xffffff,
        ],
    },
    Scheme {
        name: "Tabby Default Light",
        foreground: 0x4d4d4c,
        background: 0xffffff,
        cursor: 0x4d4d4c,
        ansi: [
            0x000000, 0xc82829, 0x718c00, 0xeab700, 0x4271ae, 0x8959a8, 0x3e999f, 0xffffff,
            0x000000, 0xc82829, 0x718c00, 0xeab700, 0x4271ae, 0x8959a8, 0x3e999f, 0xffffff,
        ],
    },
];

/// Dusk, Tabby's defaults, then the community schemes.
#[must_use]
pub fn builtin_schemes() -> &'static [Scheme] {
    static ALL: OnceLock<Vec<Scheme>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Vec::with_capacity(COMMUNITY_SCHEMES.len() + 1 + TABBY_DEFAULTS.len());
        all.push(dusk());
        all.extend(TABBY_DEFAULTS);
        all.extend(COMMUNITY_SCHEMES.iter().copied().filter(|scheme| {
            scheme.name != "Dusk" && TABBY_DEFAULTS.iter().all(|own| own.name != scheme.name)
        }));
        all
    })
}

/// Finds a scheme by exact name.
#[must_use]
pub fn find_scheme(name: &str) -> Option<&'static Scheme> {
    if name == "Dusk" {
        return builtin_schemes().first();
    }
    TABBY_DEFAULTS
        .iter()
        .chain(COMMUNITY_SCHEMES)
        .find(|scheme| scheme.name == name)
}

/// The user's schemes from the configuration, in order. Invalid ones (a color that is not
/// `#rrggbb`, fewer than 16 colors) are left out.
///
/// Each distinct scheme is allocated once and kept for the life of the process, so the pages and
/// themes that hold `&'static Scheme` work unchanged; memory grows only with schemes the user
/// actually makes.
#[must_use]
pub fn custom_schemes(config: &dt_config::Config) -> Vec<&'static Scheme> {
    config
        .appearance
        .custom_color_schemes
        .iter()
        .filter_map(intern_custom)
        .collect()
}

/// Finds a scheme by name: the user's first, then the built-in ones.
#[must_use]
pub fn find_scheme_in(config: &dt_config::Config, name: &str) -> Option<&'static Scheme> {
    custom_schemes(config)
        .into_iter()
        .find(|scheme| scheme.name == name)
        .or_else(|| find_scheme(name))
}

fn intern_custom(custom: &dt_config::CustomColorScheme) -> Option<&'static Scheme> {
    use std::sync::{Mutex, OnceLock};
    static INTERNED: OnceLock<Mutex<Vec<&'static Scheme>>> = OnceLock::new();
    let mut ansi = [0u32; 16];
    for (slot, text) in ansi.iter_mut().zip(&custom.colors) {
        *slot = color(text)?;
    }
    if custom.colors.len() < 16 || custom.name.trim().is_empty() {
        return None;
    }
    let (foreground, background) = (color(&custom.foreground)?, color(&custom.background)?);
    let cursor = color(&custom.cursor).unwrap_or(foreground);
    let mut interned = INTERNED
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .ok()?;
    let same = |scheme: &&&'static Scheme| {
        scheme.name == custom.name
            && scheme.foreground == foreground
            && scheme.background == background
            && scheme.cursor == cursor
            && scheme.ansi == ansi
    };
    if let Some(scheme) = interned.iter().find(same) {
        return Some(scheme);
    }
    let name: &'static str = Box::leak(custom.name.clone().into_boxed_str());
    let scheme: &'static Scheme = Box::leak(Box::new(Scheme {
        name,
        foreground,
        background,
        cursor,
        ansi,
    }));
    interned.push(scheme);
    Some(scheme)
}

fn color(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Parses an Xresources color scheme. All 16 colors are required.
#[must_use]
pub fn parse_xrdb(name: &'static str, text: &str) -> Option<Scheme> {
    let (mut foreground, mut background, mut cursor) = (None, None, None);
    let mut ansi = [None; 16];
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('!') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().trim_start_matches('*').trim_start_matches('.');
        let value = color(value);
        match key {
            "foreground" => foreground = value,
            "background" => background = value,
            "cursorColor" => cursor = value,
            _ => {
                if let Some(slot) = key
                    .strip_prefix("color")
                    .and_then(|index| index.parse::<usize>().ok())
                    .and_then(|index| ansi.get_mut(index))
                {
                    *slot = value;
                }
            }
        }
    }
    let foreground = foreground?;
    let mut colors = [0; 16];
    for (target, value) in colors.iter_mut().zip(ansi) {
        *target = value?;
    }
    Some(Scheme {
        name,
        foreground,
        background: background?,
        cursor: cursor.unwrap_or(foreground),
        ansi: colors,
    })
}
