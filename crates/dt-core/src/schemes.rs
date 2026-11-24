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

/// Dusk followed by the community schemes.
#[must_use]
pub fn builtin_schemes() -> &'static [Scheme] {
    static ALL: OnceLock<Vec<Scheme>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Vec::with_capacity(COMMUNITY_SCHEMES.len() + 1);
        all.push(dusk());
        all.extend(
            COMMUNITY_SCHEMES
                .iter()
                .copied()
                .filter(|scheme| scheme.name != "Dusk"),
        );
        all
    })
}

/// Finds a scheme by exact name.
#[must_use]
pub fn find_scheme(name: &str) -> Option<&'static Scheme> {
    if name == "Dusk" {
        return builtin_schemes().first();
    }
    COMMUNITY_SCHEMES.iter().find(|scheme| scheme.name == name)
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
