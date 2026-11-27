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

/// The schemes of the built-in UI themes, named after them (owner, 2026-11-27): the theme's
/// background, its text as the foreground (at least 7:1), and ANSI 1 to 7 and 9 to 15 at least
/// 3:1 on the background. The colors take the theme's error, success, warning, primary, violet
/// and info hues, with only their HSL lightness moved; colors 0 and 8 are the surface (the text
/// on light themes) and the muted text. The cursor is the accent, or the text when the accent
/// does not reach 3:1.
#[rustfmt::skip]
#[allow(clippy::unreadable_literal, reason = "color table")]
const THEME_SCHEMES: [Scheme; 9] = [
    Scheme { name: "Dusk Term", foreground: 0xD6DBE5, background: 0x131313, cursor: 0xD6DBE5, ansi: [0x242424, 0xF87171, 0x6EE7B7, 0xFCD34D, 0x3682C3, 0xB39DF5, 0x7DD3FC, 0xD6DBE5, 0x74767B, 0xFA9898, 0x91EDC8, 0xFDDD75, 0x5396CF, 0xD0C2F9, 0xA5E0FD, 0xE9EBF1] },
    Scheme { name: "Dusk Raccoon", foreground: 0xE2EDF5, background: 0x0A1924, cursor: 0x95FEA2, ansi: [0x113E5D, 0xF87171, 0x6EE7B7, 0xFCD34D, 0x4EA8DE, 0xC4B5FD, 0x7DD3FC, 0xE2EDF5, 0x87A9C2, 0xFA9898, 0x91EDC8, 0xFDDD75, 0x70B9E4, 0xE4DDFE, 0xA5E0FD, 0xF9FBFD] },
    Scheme { name: "Light Raccoon", foreground: 0x0F2537, background: 0xF4F8FA, cursor: 0x15803D, ansi: [0x0F2537, 0xDC2525, 0x117B38, 0xA15804, 0x113E5D, 0x6D28D9, 0x0277B4, 0x65859F, 0x526E84, 0xE55C5C, 0x169E48, 0xCF7105, 0x278FD7, 0x9F72E6, 0x0290DA, 0x708EA6] },
    Scheme { name: "Charcoal", foreground: 0xDFDCD6, background: 0x1C1B19, cursor: 0x8AB17D, ansi: [0x262522, 0xE07A5F, 0x8AB17D, 0xE9C46A, 0xD4A373, 0xB8A1D9, 0x7F9EB2, 0xDFDCD6, 0x969188, 0xE79681, 0xA1C096, 0xEED28E, 0xDEB892, 0xCEBEE5, 0x98B1C1, 0xECEBE7] },
    Scheme { name: "Warm Paper", foreground: 0x2B2A27, background: 0xF5F2EB, cursor: 0x588157, ansi: [0x2B2A27, 0xBC4749, 0x437050, 0x885F16, 0x3D5A80, 0x6B4E8A, 0x417494, 0x837E74, 0x6A665E, 0xC96A6B, 0x589269, 0xB17B1D, 0x6688B6, 0x967AB4, 0x508CB2, 0x8B867C] },
    Scheme { name: "Deep Raccoon", foreground: 0xD8E3EB, background: 0x0B1D2B, cursor: 0xB9A3F0, ansi: [0x113E5D, 0xF2848A, 0x7FD1A0, 0xE8C170, 0x6CB4E0, 0xD4C4FA, 0x6FD0D8, 0xD8E3EB, 0x93A9BA, 0xF6A9AD, 0x9DDCB6, 0xEED093, 0x8EC5E7, 0xEFEAFD, 0x8FDAE1, 0xECF2F5] },
    Scheme { name: "Shallow Raccoon", foreground: 0x16293A, background: 0xF4F7F9, cursor: 0x6B45B8, ansi: [0x16293A, 0xB0262C, 0x1C6E43, 0x8A5700, 0x113E5D, 0x7C3AED, 0x0B6A80, 0x67859D, 0x4C6376, 0xDD6066, 0x279B5E, 0xC07900, 0x278FD7, 0x9E6DF2, 0x0F95B4, 0x728DA4] },
    Scheme { name: "Focus Dark", foreground: 0xC8CED5, background: 0x1C2026, cursor: 0xCDAA80, ansi: [0x252B33, 0xDB8E8E, 0x93BF98, 0xD6B470, 0x86B3CC, 0xB4A7D6, 0xA3ADE0, 0xC8CED5, 0x8F98A2, 0xE5ADAD, 0xADCEB0, 0xDFC590, 0xA3C5D8, 0xCCC3E3, 0xC2C8EA, 0xD9DDE2] },
    Scheme { name: "Focus Light", foreground: 0x2C3036, background: 0xF3EFE6, cursor: 0x8A4F33, ansi: [0x2C3036, 0x9E3B3B, 0x3B6E48, 0x7A5712, 0x2E5A78, 0x5E4A8C, 0x4A5FA0, 0x787D85, 0x5C6066, 0xC76868, 0x4E925F, 0xAD7B1A, 0x478AB8, 0x8D7AB9, 0x7082BD, 0x80858D] },
];

/// The scheme of the built-in UI theme `name`, if it is one.
#[must_use]
pub fn theme_scheme(name: &str) -> Option<&'static Scheme> {
    THEME_SCHEMES.iter().find(|scheme| scheme.name == name)
}

/// The Dusk scheme, the fallback when a saved scheme is gone.
#[must_use]
pub fn dusk_scheme() -> &'static Scheme {
    static DUSK: Scheme = dusk();
    &DUSK
}

/// Dusk, the UI themes' schemes, Tabby's defaults, then the community schemes.
#[must_use]
pub fn builtin_schemes() -> &'static [Scheme] {
    static ALL: OnceLock<Vec<Scheme>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Vec::with_capacity(
            COMMUNITY_SCHEMES.len() + 1 + THEME_SCHEMES.len() + TABBY_DEFAULTS.len(),
        );
        all.push(dusk());
        all.extend(THEME_SCHEMES);
        all.extend(TABBY_DEFAULTS);
        all.extend(COMMUNITY_SCHEMES.iter().copied().filter(|scheme| {
            scheme.name != "Dusk"
                && THEME_SCHEMES
                    .iter()
                    .chain(&TABBY_DEFAULTS)
                    .all(|own| own.name != scheme.name)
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
    THEME_SCHEMES
        .iter()
        .chain(&TABBY_DEFAULTS)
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
