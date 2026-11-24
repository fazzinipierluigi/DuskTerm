//! The default "dusk" palette.

use crate::schemes::Scheme;

/// Colors as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Theme {
    pub background: u32,
    pub panel: u32,
    pub foreground: u32,
    pub muted: u32,
    pub accent: u32,
    pub violet: u32,
    pub cursor: u32,
    pub cursor_text: u32,
    pub selection_bg: u32,
    pub selection_fg: u32,
    pub ansi: [u32; 16],
}

impl Theme {
    /// Night blue, violet and amber.
    #[must_use]
    pub const fn dusk() -> Self {
        Self {
            background: 0x12_14_2B,
            panel: 0x1C_1F_3D,
            foreground: 0xDD_DF_F5,
            muted: 0xA3_A8_CF,
            accent: 0xF5_B2_5C,
            violet: 0xB3_9D_F5,
            cursor: 0xF5_B2_5C,
            cursor_text: 0x12_14_2B,
            selection_bg: 0x4A_3F_8C,
            selection_fg: 0xFF_FF_FF,
            ansi: [
                0x2A_2D_52, 0xFF_7A_90, 0x8F_E3_9C, 0xF5_C8_6B, 0x82_AA_FF, 0xC7_A3_FF, 0x6F_E0_E8,
                0xD5_D8_F0, 0x7F_84_B3, 0xFF_9A_AC, 0xB0_F2_B9, 0xFF_DD_8F, 0xA8_C4_FF, 0xDB_C2_FF,
                0x9B_EE_F2, 0xFF_FF_FF,
            ],
        }
    }

    /// Applies a terminal color scheme, deriving UI colors from it.
    #[must_use]
    pub fn with_scheme(&self, scheme: &Scheme) -> Self {
        if scheme.name == "Dusk" {
            return Self::dusk();
        }
        let dark = luminance(scheme.background) < 0.5;
        let toward = if dark { 0xFF_FF_FF } else { 0x00_00_00 };
        let highlight = mix(scheme.background, scheme.ansi[4], 0.45);
        let highlight_text =
            if contrast_ratio(0xFF_FF_FF, highlight) >= contrast_ratio(0, highlight) {
                0xFF_FF_FF
            } else {
                0
            };
        Self {
            background: scheme.background,
            panel: mix(scheme.background, toward, 0.07),
            foreground: scheme.foreground,
            muted: mix(scheme.foreground, scheme.background, 0.3),
            accent: self.accent,
            violet: self.violet,
            cursor: scheme.cursor,
            cursor_text: scheme.background,
            selection_bg: highlight,
            selection_fg: highlight_text,
            ansi: scheme.ansi,
        }
    }

    /// Resolves an xterm 256-color index.
    #[must_use]
    pub const fn indexed(&self, index: u8) -> u32 {
        const fn level(value: u32) -> u32 {
            if value == 0 { 0 } else { 55 + value * 40 }
        }
        match index {
            0..=15 => self.ansi[index as usize],
            16..=231 => {
                let value = index as u32 - 16;
                (level(value / 36) << 16) | (level((value / 6) % 6) << 8) | level(value % 6)
            }
            232..=255 => {
                let gray = 8 + (index as u32 - 232) * 10;
                (gray << 16) | (gray << 8) | gray
            }
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dusk()
    }
}

#[allow(clippy::cast_precision_loss, reason = "color channels are at most 255")]
fn luminance(color: u32) -> f32 {
    let channel = |shift: u32| {
        let value = ((color >> shift) & 0xff) as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "channels stay in 0..=255"
)]
fn mix(from: u32, to: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = (
            ((from >> shift) & 0xff) as f32,
            ((to >> shift) & 0xff) as f32,
        );
        ((a + (b - a) * amount).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// WCAG contrast ratio between two colors.
#[must_use]
pub fn contrast_ratio(fg: u32, bg: u32) -> f32 {
    let (a, b) = (luminance(fg), luminance(bg));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
