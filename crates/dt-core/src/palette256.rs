//! Tabby's generated 256-color palette (`terminal.paletteGenerate`): indices 16 to 255 come from
//! the scheme's first eight colors, background and foreground, interpolated in CIELAB.
//! Translated from Tabby's `generatePalette.ts` (MIT).
#![allow(
    clippy::many_single_char_names,
    reason = "r, g, b, x, y, z are the color-space names"
)]

#[derive(Clone, Copy, Debug)]
struct Lab {
    l: f64,
    a: f64,
    b: f64,
}

fn to_linear(channel: u32) -> f64 {
    let value = f64::from(channel & 0xff) / 255.0;
    if value > 0.040_45 {
        ((value + 0.055) / 1.055).powf(2.4)
    } else {
        value / 12.92
    }
}

fn lab_component(value: f64) -> f64 {
    if value > 0.008_856 {
        value.cbrt()
    } else {
        7.787 * value + 16.0 / 116.0
    }
}

fn rgb_to_lab(color: u32) -> Lab {
    let (r, g, b) = (
        to_linear(color >> 16),
        to_linear(color >> 8),
        to_linear(color),
    );
    let x = lab_component((r * 0.412_456_4 + g * 0.357_576_1 + b * 0.180_437_5) / 0.950_47);
    let y = lab_component(r * 0.212_672_9 + g * 0.715_152_2 + b * 0.072_175_0);
    let z = lab_component((r * 0.019_333_9 + g * 0.119_192_0 + b * 0.950_304_1) / 1.088_83);
    Lab {
        l: 116.0 * y - 16.0,
        a: 500.0 * (x - y),
        b: 200.0 * (y - z),
    }
}

fn from_lab_component(value: f64) -> f64 {
    let cube = value * value * value;
    if cube > 0.008_856 {
        cube
    } else {
        (value - 16.0 / 116.0) / 7.787
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "channels are clamped to 0..=255"
)]
fn lab_to_rgb(lab: Lab) -> u32 {
    let y = (lab.l + 16.0) / 116.0;
    let x = lab.a / 500.0 + y;
    let z = y - lab.b / 200.0;
    let (xf, yf, zf) = (
        from_lab_component(x) * 0.950_47,
        from_lab_component(y),
        from_lab_component(z) * 1.088_83,
    );
    let r = xf * 3.240_454_2 - yf * 1.537_138_5 - zf * 0.498_531_4;
    let g = -xf * 0.969_266_0 + yf * 1.876_010_8 + zf * 0.041_556_0;
    let b = xf * 0.055_643_4 - yf * 0.204_025_9 + zf * 1.057_225_2;
    let gamma = |value: f64| {
        let encoded = if value > 0.003_130_8 {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        } else {
            12.92 * value
        };
        (encoded.clamp(0.0, 1.0) * 255.0).round() as u32
    };
    (gamma(r) << 16) | (gamma(g) << 8) | gamma(b)
}

fn lerp(t: f64, from: Lab, to: Lab) -> Lab {
    Lab {
        l: from.l + t * (to.l - from.l),
        a: from.a + t * (to.a - from.a),
        b: from.b + t * (to.b - from.b),
    }
}

/// Colors 16 to 255 for a scheme. Light schemes are inverted (the cube runs from foreground to
/// background) unless `harmonious` is set, as Tabby's Harmonious palette option.
#[must_use]
pub fn generate(
    base: &[u32; 16],
    background: u32,
    foreground: u32,
    harmonious: bool,
) -> [u32; 240] {
    let base8: Vec<Lab> = base[..8].iter().map(|color| rgb_to_lab(*color)).collect();
    let (bg, fg) = (rgb_to_lab(background), rgb_to_lab(foreground));
    let invert = fg.l < bg.l && !harmonious;
    let (corner0, corner7) = if invert { (fg, bg) } else { (bg, fg) };
    let mut palette = [0; 240];
    let mut index = 0;
    for red in 0..6_u8 {
        let tr = f64::from(red) / 5.0;
        let c0 = lerp(tr, corner0, base8[1]);
        let c1 = lerp(tr, base8[2], base8[3]);
        let c2 = lerp(tr, base8[4], base8[5]);
        let c3 = lerp(tr, base8[6], corner7);
        for green in 0..6_u8 {
            let tg = f64::from(green) / 5.0;
            let (c4, c5) = (lerp(tg, c0, c1), lerp(tg, c2, c3));
            for blue in 0..6_u8 {
                palette[index] = lab_to_rgb(lerp(f64::from(blue) / 5.0, c4, c5));
                index += 1;
            }
        }
    }
    for step in 0..24_u8 {
        let t = f64::from(step + 1) / 25.0;
        palette[index] = lab_to_rgb(lerp(t, corner0, corner7));
        index += 1;
    }
    palette
}

/// A shared copy of `palette`, so `Theme` stays small and `Copy`. Each distinct palette is
/// stored once for the life of the process: at most one per scheme and harmonious setting.
#[must_use]
pub fn interned(palette: [u32; 240]) -> &'static [u32; 240] {
    static PALETTES: std::sync::Mutex<Vec<&'static [u32; 240]>> = std::sync::Mutex::new(Vec::new());
    let mut palettes = PALETTES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = palettes.iter().find(|stored| ***stored == palette) {
        return found;
    }
    let stored: &'static [u32; 240] = Box::leak(Box::new(palette));
    palettes.push(stored);
    stored
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: [u32; 16] = [
        0x00_0000, 0xff_0000, 0x00_ff00, 0xff_ff00, 0x00_00ff, 0xff_00ff, 0x00_ffff, 0xff_ffff,
        0x80_8080, 0xff_8080, 0x80_ff80, 0xff_ff80, 0x80_80ff, 0xff_80ff, 0x80_ffff, 0xff_ffff,
    ];

    #[test]
    fn interned_palettes_are_shared() {
        let first = interned(generate(&BASE, 0x17_1717, 0xca_caca, false));
        let second = interned(generate(&BASE, 0x17_1717, 0xca_caca, false));
        assert!(std::ptr::eq(first, second));
    }

    #[test]
    fn lab_round_trips_rgb() {
        for color in [0x00_0000, 0xff_ffff, 0x12_3456, 0xca_caca, 0x17_1717] {
            assert_eq!(lab_to_rgb(rgb_to_lab(color)), color, "{color:06x}");
        }
    }

    #[test]
    fn dark_scheme_cube_runs_from_background_to_foreground() {
        let palette = generate(&BASE, 0x17_1717, 0xca_caca, false);
        // Index 16 is the background corner, 231 the foreground corner.
        assert_eq!(palette[0], 0x17_1717);
        assert_eq!(palette[215], 0xca_caca);
        // The grayscale ramp gets lighter from 232 to 255.
        assert!(palette[216] < palette[239]);
    }

    #[test]
    fn light_scheme_inverts_unless_harmonious() {
        let inverted = generate(&BASE, 0xff_ffff, 0x4d_4d4c, false);
        assert_eq!(inverted[0], 0x4d_4d4c);
        let harmonious = generate(&BASE, 0xff_ffff, 0x4d_4d4c, true);
        assert_eq!(harmonious[0], 0xff_ffff);
    }
}
