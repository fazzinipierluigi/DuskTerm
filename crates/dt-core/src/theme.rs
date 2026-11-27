//! The default "dusk" palette.

use crate::schemes::Scheme;

/// The accent on dark backgrounds: mint (owner, 2026-11-25).
pub const ACCENT_DARK: u32 = 0x95_FE_A2;
/// The accent on light backgrounds: Light Raccoon's green accent (owner, 2026-11-27; Light
/// Raccoon's deep blue primary before).
pub const ACCENT_LIGHT: u32 = 0x15_80_3D;
/// Primary, success, warning, error and info of Dusk Raccoon, for dark backgrounds.
const SEMANTIC_DARK: [u32; 5] = [0x4E_A8_DE, 0x6E_E7_B7, 0xFC_D3_4D, 0xF8_71_71, 0x7D_D3_FC];
/// Primary, success, warning, error and info of Light Raccoon, for light backgrounds.
const SEMANTIC_LIGHT: [u32; 5] = [0x11_3E_5D, 0x11_7B_38, 0xA1_58_04, 0xDC_26_26, 0x02_84_C7];
/// The AI violet of Dusk Raccoon and of Light Raccoon, used when following the scheme.
const VIOLET_DARK: u32 = 0xC4_B5_FD;
const VIOLET_LIGHT: u32 = 0x6D_28_D9;

/// Colors as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Theme {
    /// Window and interface background. Under a fixed UI theme it differs from the terminal's.
    pub background: u32,
    pub panel: u32,
    /// Tab bar and title bar background, as Tabby's `--theme-bg-more-2`.
    pub chrome: u32,
    /// Inactive tab text and window control glyphs on `chrome`.
    pub chrome_text: u32,
    /// Interface text. Under a fixed UI theme, the theme's `chrome_text`.
    pub foreground: u32,
    pub muted: u32,
    pub accent: u32,
    /// Primary buttons, links, focus rings and the current-tab indicator.
    pub primary: u32,
    /// Status colors: dots, notices, validation and badges.
    pub success: u32,
    pub warning: u32,
    pub error: u32,
    pub info: u32,
    pub violet: u32,
    /// Default cell background of the terminal, always from the color scheme.
    pub terminal_background: u32,
    /// Default cell text of the terminal, always from the color scheme.
    pub terminal_foreground: u32,
    pub cursor: u32,
    pub cursor_text: u32,
    /// Selected text in the terminal, always from the color scheme.
    pub selection_bg: u32,
    pub selection_fg: u32,
    /// Selected items in interface lists, menus and button groups: the scheme's selection when
    /// following it, the UI theme's accent under a fixed theme.
    pub selected_bg: u32,
    pub selected_fg: u32,
    pub ansi: [u32; 16],
    /// Colors 16 to 255 generated from the scheme, as Tabby's `terminal.paletteGenerate`.
    /// `None` keeps the standard xterm cube and grayscale ramp.
    pub extended: Option<&'static [u32; 240]>,
    /// Bold text in colors 0 to 7 is drawn with 8 to 15.
    pub bold_is_bright: bool,
    /// Opacity of the window's backgrounds, 255 opaque, as Tabby's window opacity.
    pub alpha: u8,
}

impl Theme {
    /// Night blue, violet and mint.
    #[must_use]
    pub const fn dusk() -> Self {
        Self {
            background: 0x12_14_2B,
            panel: 0x1C_1F_3D,
            chrome: 0x0A_0B_18,
            chrome_text: 0x89_8A_9D,
            foreground: 0xDD_DF_F5,
            muted: 0xA3_A8_CF,
            accent: ACCENT_DARK,
            primary: SEMANTIC_DARK[0],
            success: SEMANTIC_DARK[1],
            warning: SEMANTIC_DARK[2],
            error: SEMANTIC_DARK[3],
            info: SEMANTIC_DARK[4],
            violet: 0xB3_9D_F5,
            terminal_background: 0x12_14_2B,
            terminal_foreground: 0xDD_DF_F5,
            cursor: ACCENT_DARK,
            cursor_text: 0x12_14_2B,
            selection_bg: 0x4A_3F_8C,
            selection_fg: 0xFF_FF_FF,
            selected_bg: 0x4A_3F_8C,
            selected_fg: 0xFF_FF_FF,
            ansi: [
                0x2A_2D_52, 0xFF_7A_90, 0x8F_E3_9C, 0xF5_C8_6B, 0x82_AA_FF, 0xC7_A3_FF, 0x6F_E0_E8,
                0xD5_D8_F0, 0x7F_84_B3, 0xFF_9A_AC, 0xB0_F2_B9, 0xFF_DD_8F, 0xA8_C4_FF, 0xDB_C2_FF,
                0x9B_EE_F2, 0xFF_FF_FF,
            ],
            extended: None,
            bold_is_bright: true,
            alpha: 255,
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
        // Tabby darkens a dark background twice by 25% of its lightness, and lightens a light one.
        let chrome = scale_lightness(scheme.background, if dark { 0.5625 } else { 1.5625 });
        let [primary, success, warning, error, info] =
            if dark { SEMANTIC_DARK } else { SEMANTIC_LIGHT };
        Self {
            background: scheme.background,
            panel: mix(scheme.background, toward, 0.07),
            chrome,
            chrome_text: dimmed(scheme.foreground, chrome),
            foreground: scheme.foreground,
            // Readable on the background and the panel: a light scheme's mix gave 3.8:1.
            muted: readable_by_lightness(
                mix(scheme.foreground, scheme.background, 0.3),
                &[scheme.background, mix(scheme.background, toward, 0.07)],
                4.5,
            ),
            accent: if dark { ACCENT_DARK } else { ACCENT_LIGHT },
            primary,
            success,
            warning,
            error,
            info,
            violet: if dark { VIOLET_DARK } else { VIOLET_LIGHT },
            terminal_background: scheme.background,
            terminal_foreground: scheme.foreground,
            cursor: scheme.cursor,
            cursor_text: scheme.background,
            selection_bg: highlight,
            selection_fg: highlight_text,
            selected_bg: highlight,
            selected_fg: highlight_text,
            ansi: scheme.ansi,
            extended: None,
            bold_is_bright: self.bold_is_bright,
            alpha: self.alpha,
        }
    }

    /// Generates colors 16 to 255 from the 16 base colors, background and foreground.
    #[must_use]
    pub fn with_generated_palette(mut self, harmonious: bool) -> Self {
        self.extended = Some(crate::palette256::interned(crate::palette256::generate(
            &self.ansi,
            self.terminal_background,
            self.terminal_foreground,
            harmonious,
        )));
        self
    }

    /// Background of the active tab. Tabby draws it in the window background over a darker bar;
    /// when the bar is the background itself, as under the owner's themes, the surface marks it.
    #[must_use]
    pub const fn active_tab(&self) -> u32 {
        if self.chrome == self.background {
            self.panel
        } else {
            self.background
        }
    }

    /// Resolves an xterm 256-color index.
    #[must_use]
    pub const fn indexed(&self, index: u8) -> u32 {
        const fn level(value: u32) -> u32 {
            if value == 0 { 0 } else { 55 + value * 40 }
        }
        if let (Some(extended), 16..=255) = (self.extended, index) {
            return extended[index as usize - 16];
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

pub use dt_config::{FOLLOW_SCHEME, FOLLOW_SYSTEM, FOLLOW_UI_THEME};

/// A UI theme with fixed chrome colors that do not follow the terminal color scheme.
/// Only the interface tokens: the terminal colors always come from the scheme.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiTheme {
    pub name: String,
    pub background: u32,
    pub panel: u32,
    pub chrome: u32,
    pub chrome_text: u32,
    pub muted: u32,
    pub accent: u32,
    pub primary: u32,
    pub success: u32,
    pub warning: u32,
    pub error: u32,
    pub info: u32,
    /// The AI assistant's labels, readable on `panel`.
    pub violet: u32,
}

impl UiTheme {
    /// The interface colors of a resolved look, such as "Follow the color scheme" on the current
    /// scheme, as a UI theme named `name`: what the theme editor starts a copy from.
    #[must_use]
    pub fn from_resolved(name: &str, theme: &Theme) -> Self {
        Self {
            name: name.to_owned(),
            background: theme.background,
            panel: theme.panel,
            chrome: theme.chrome,
            chrome_text: theme.foreground,
            muted: theme.muted,
            accent: theme.accent,
            primary: theme.primary,
            success: theme.success,
            warning: theme.warning,
            error: theme.error,
            info: theme.info,
            violet: theme.violet,
        }
    }
}

/// The contrast below which the theme editor warns, without refusing the color (WCAG AA).
pub const MIN_CONTRAST: f32 = 4.5;

/// One color the theme editor offers: the owner's ten categories, in the order of the owner's
/// table, then the AI violet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeColor {
    Background,
    Surface,
    Primary,
    Accent,
    Text,
    Success,
    Warning,
    Error,
    Info,
    TextMuted,
    Violet,
}

impl ThemeColor {
    pub const ALL: [Self; 11] = [
        Self::Background,
        Self::Surface,
        Self::Primary,
        Self::Accent,
        Self::Text,
        Self::Success,
        Self::Warning,
        Self::Error,
        Self::Info,
        Self::TextMuted,
        Self::Violet,
    ];

    /// The English label, translated where it is shown.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Background => "Background",
            Self::Surface => "Surface",
            Self::Primary => "Primary",
            Self::Accent => "Accent",
            Self::Text => "Text",
            Self::Success => "Success",
            Self::Warning => "Warning",
            Self::Error => "Error",
            Self::Info => "Info",
            Self::TextMuted => "Text muted",
            Self::Violet => "Violet",
        }
    }

    #[must_use]
    pub const fn get(self, theme: &UiTheme) -> u32 {
        match self {
            Self::Background => theme.background,
            Self::Surface => theme.panel,
            Self::Primary => theme.primary,
            Self::Accent => theme.accent,
            Self::Text => theme.chrome_text,
            Self::Success => theme.success,
            Self::Warning => theme.warning,
            Self::Error => theme.error,
            Self::Info => theme.info,
            Self::TextMuted => theme.muted,
            Self::Violet => theme.violet,
        }
    }

    /// Sets the color. The background is also the tab bar and title bar, as in the owner's
    /// themes.
    pub const fn set(self, theme: &mut UiTheme, color: u32) {
        let color = color & 0x00ff_ffff;
        match self {
            Self::Background => {
                theme.background = color;
                theme.chrome = color;
            }
            Self::Surface => theme.panel = color,
            Self::Primary => theme.primary = color,
            Self::Accent => theme.accent = color,
            Self::Text => theme.chrome_text = color,
            Self::Success => theme.success = color,
            Self::Warning => theme.warning = color,
            Self::Error => theme.error = color,
            Self::Info => theme.info = color,
            Self::TextMuted => theme.muted = color,
            Self::Violet => theme.violet = color,
        }
    }

    /// The lowest WCAG contrast where the color is used: the text on the background or the
    /// surface for those two; for every other color, the color on the background and on the
    /// surface. Below [`MIN_CONTRAST`] the editor warns.
    #[must_use]
    pub fn contrast(self, theme: &UiTheme) -> f32 {
        match self {
            Self::Background | Self::Surface => contrast_ratio(theme.chrome_text, self.get(theme)),
            _ => {
                let color = self.get(theme);
                contrast_ratio(color, theme.background).min(contrast_ratio(color, theme.panel))
            }
        }
    }
}

/// Whether a color reads as a dark background (WCAG relative luminance below one half).
#[must_use]
pub fn is_dark(color: u32) -> bool {
    luminance(color) < 0.5
}

/// The default UI theme (owner, 2026-11-26).
pub use dt_config::DEFAULT_UI_THEME;

/// One of the owner's themes from its ten colors, in the order of the owner's table:
/// background, surface, primary, accent, text, success, warning, error, info, text muted; then
/// the AI violet, which the owner's table has not. The background is also the tab bar and title
/// bar.
fn owner_theme(name: &str, colors: [u32; 10], violet: u32) -> UiTheme {
    let [
        background,
        surface,
        primary,
        accent,
        text,
        success,
        warning,
        error,
        info,
        muted,
    ] = colors;
    UiTheme {
        name: name.to_owned(),
        background,
        panel: surface,
        chrome: background,
        chrome_text: text,
        muted,
        accent,
        primary,
        success,
        warning,
        error,
        info,
        violet,
    }
}

/// Index of Dusk Term in [`builtin_ui_themes`], the dark theme of [`FOLLOW_SYSTEM`] by default.
const DEFAULT_DARK: usize = 0;
/// Index of Dusk Raccoon in [`builtin_ui_themes`], the dark base of theme files.
const DARK_BASE: usize = 1;
/// Index of Light Raccoon in [`builtin_ui_themes`], the light base of theme files.
const LIGHT_BASE: usize = 2;

/// The owner's themes. In the eight themes after Dusk Term, muted, warning and success were
/// raised to 4.5:1 on background and surface by HSL lightness only (owner, 2026-11-27).
#[allow(
    clippy::mistyped_literal_suffixes,
    reason = "0x88_5F_16 is a color, not a u16"
)]
static THEMES: std::sync::LazyLock<[UiTheme; 9]> = std::sync::LazyLock::new(|| {
    [
        // The owner's default (2026-11-27), kept exactly (decision 1 of 2026-11-27).
        owner_theme(
            "Dusk Term",
            [
                0x13_13_13, 0x24_24_24, 0x1D_46_69, 0x1D_46_69, 0xD6_DB_E5, 0x6E_E7_B7, 0xFC_D3_4D,
                0xF8_71_71, 0x7D_D3_FC, 0x74_76_7B,
            ],
            0xB3_9D_F5,
        ),
        // Muted raised from #7FA3BE (2026-11-27).
        owner_theme(
            "Dusk Raccoon",
            [
                0x0A_19_24, 0x11_3E_5D, 0x4E_A8_DE, 0x95_FE_A2, 0xE2_ED_F5, 0x6E_E7_B7, 0xFC_D3_4D,
                0xF8_71_71, 0x7D_D3_FC, 0x87_A9_C2,
            ],
            0xC4_B5_FD,
        ),
        // Success, warning and muted darkened from #16A34A, #D97706 and #56748B (2026-11-27).
        owner_theme(
            "Light Raccoon",
            [
                0xF4_F8_FA, 0xE3_EE_F5, 0x11_3E_5D, 0x15_80_3D, 0x0F_25_37, 0x11_7B_38, 0xA1_58_04,
                0xDC_26_26, 0x02_84_C7, 0x52_6E_84,
            ],
            0x6D_28_D9,
        ),
        owner_theme(
            "Charcoal",
            [
                0x1C_1B_19, 0x26_25_22, 0xD4_A3_73, 0x8A_B1_7D, 0xDF_DC_D6, 0x8A_B1_7D, 0xE9_C4_6A,
                0xE0_7A_5F, 0x7F_9E_B2, 0x96_91_88,
            ],
            0xB8_A1_D9,
        ),
        // Success, warning and muted darkened from #4A7C59, #B57F1D and #78736A (2026-11-27).
        owner_theme(
            "Warm Paper",
            [
                0xF5_F2_EB, 0xEA_E5_D9, 0x3D_5A_80, 0x58_81_57, 0x2B_2A_27, 0x43_70_50, 0x88_5F_16,
                0xBC_47_49, 0x45_7B_9D, 0x6A_66_5E,
            ],
            0x6B_4E_8A,
        ),
        owner_theme(
            "Deep Raccoon",
            [
                0x0B_1D_2B, 0x11_3E_5D, 0x6C_B4_E0, 0xB9_A3_F0, 0xD8_E3_EB, 0x7F_D1_A0, 0xE8_C1_70,
                0xF2_84_8A, 0x6F_D0_D8, 0x93_A9_BA,
            ],
            0xD4_C4_FA,
        ),
        owner_theme(
            "Shallow Raccoon",
            [
                0xF4_F7_F9, 0xE2_EA_F0, 0x11_3E_5D, 0x6B_45_B8, 0x16_29_3A, 0x1C_6E_43, 0x8A_57_00,
                0xB0_26_2C, 0x0B_6A_80, 0x4C_63_76,
            ],
            0x7C_3A_ED,
        ),
        owner_theme(
            "Focus Dark",
            [
                0x1C_20_26, 0x25_2B_33, 0x86_B3_CC, 0xCD_AA_80, 0xC8_CE_D5, 0x93_BF_98, 0xD6_B4_70,
                0xDB_8E_8E, 0xA3_AD_E0, 0x8F_98_A2,
            ],
            0xB4_A7_D6,
        ),
        owner_theme(
            "Focus Light",
            [
                0xF3_EF_E6, 0xE7_E1_D4, 0x2E_5A_78, 0x8A_4F_33, 0x2C_30_36, 0x3B_6E_48, 0x7A_57_12,
                0x9E_3B_3B, 0x4A_5F_A0, 0x5C_60_66,
            ],
            0x5E_4A_8C,
        ),
    ]
});

/// The fixed themes `DuskTerm` ships, after Tabby's "Follow the color scheme" and "Follow the
/// system theme": Dusk Term, the default (owner, 2026-11-27), then the owner's eight of
/// 2026-11-26.
#[must_use]
pub fn builtin_ui_themes() -> &'static [UiTheme] {
    &*THEMES
}

/// Dusk Raccoon: the colors a theme file with `base = "dark"`, or no `base`, leaves out.
#[must_use]
pub fn dark_base() -> &'static UiTheme {
    &THEMES[DARK_BASE]
}

/// Light Raccoon: the colors a theme file with `base = "light"` leaves out.
#[must_use]
pub fn light_base() -> &'static UiTheme {
    &THEMES[LIGHT_BASE]
}

/// The UI theme in effect: under [`FOLLOW_SYSTEM`], the dark or light theme of the system
/// preference; any other name as it is.
#[must_use]
pub fn effective_ui_theme(appearance: &dt_config::Appearance, system_dark: bool) -> &str {
    if appearance.theme != FOLLOW_SYSTEM {
        &appearance.theme
    } else if system_dark {
        &appearance.dark_theme
    } else {
        &appearance.light_theme
    }
}

/// The terminal scheme of [`FOLLOW_UI_THEME`] under the UI theme `name` (already resolved with
/// [`effective_ui_theme`]). A built-in theme has its own scheme. A custom theme keeps its
/// background and text over the palette of Dusk Raccoon or Light Raccoon, whichever matches its
/// background. [`FOLLOW_SCHEME`] or an unknown name has no scheme of its own: Dusk Term's in the
/// dark slot, Light Raccoon's when `light`.
#[must_use]
pub fn coordinated_scheme(name: &str, custom: &[UiTheme], light: bool) -> Scheme {
    let fallback = if light {
        &THEMES[LIGHT_BASE]
    } else {
        &THEMES[DEFAULT_DARK]
    };
    let scheme_of = |theme: &UiTheme| crate::schemes::theme_scheme(&theme.name).copied();
    if let Some(own) = custom.iter().find(|theme| theme.name == name) {
        let base = if luminance(own.background) < 0.5 {
            &THEMES[DARK_BASE]
        } else {
            &THEMES[LIGHT_BASE]
        };
        if let Some(scheme) = scheme_of(base) {
            return Scheme {
                name: FOLLOW_UI_THEME,
                background: own.background,
                foreground: own.chrome_text,
                ..scheme
            };
        }
    }
    builtin_ui_themes()
        .iter()
        .find(|theme| theme.name == name)
        .and_then(scheme_of)
        .or_else(|| scheme_of(fallback))
        .unwrap_or_else(|| *crate::schemes::dusk_scheme())
}

/// The terminal scheme of one slot of the configuration: the light one when `light`, as Tabby's
/// `colorSchemeMode` picks it. [`FOLLOW_UI_THEME`] takes the [`coordinated_scheme`] of the UI
/// theme in effect on a dark (`system_dark`) or light system; a scheme that is gone is Dusk.
#[must_use]
pub fn slot_scheme(
    config: &dt_config::Config,
    custom: &[UiTheme],
    light: bool,
    system_dark: bool,
) -> Scheme {
    let appearance = &config.appearance;
    let name = if light {
        &appearance.light_color_scheme
    } else {
        &appearance.color_scheme
    };
    if name == FOLLOW_UI_THEME {
        return coordinated_scheme(effective_ui_theme(appearance, system_dark), custom, light);
    }
    crate::schemes::find_scheme_in(config, name)
        .copied()
        .unwrap_or_else(|| *crate::schemes::dusk_scheme())
}

/// Resolves the UI theme `name` over the terminal `scheme`, as Tabby's `appearance.theme`.
/// [`FOLLOW_SCHEME`] derives the chrome from the scheme; a custom theme, then a built-in one,
/// keeps its fixed chrome; an unknown name follows the scheme. [`FOLLOW_SYSTEM`], when the caller
/// did not resolve it with [`effective_ui_theme`], takes the default dark or light theme.
///
/// A fixed theme colors only the interface: its `background`, `panel`, `chrome`, `muted`,
/// `accent`, `primary`, status colors and violet, with `chrome_text` as the interface text, so
/// text is always read against the theme's own colors. The terminal keeps the scheme's
/// background, foreground, palette, cursor and selection.
///
/// `dark` is the appearance mode in effect: true while the dark scheme slot is used.
#[must_use]
pub fn ui_theme(name: &str, custom: &[UiTheme], scheme: &Scheme, dark: bool) -> Theme {
    let followed = Theme::dusk().with_scheme(scheme);
    let name = match name {
        FOLLOW_SCHEME => return followed,
        FOLLOW_SYSTEM if dark => THEMES[DEFAULT_DARK].name.as_str(),
        FOLLOW_SYSTEM => THEMES[LIGHT_BASE].name.as_str(),
        name => name,
    };
    let Some(fixed) = custom
        .iter()
        .chain(builtin_ui_themes())
        .find(|theme| theme.name == name)
    else {
        return followed;
    };
    // Selected items draw the background on the accent; where that is below 4.5:1 (Warm Paper's
    // 4.00:1) the text moves toward white or black. Dusk Term is kept as the owner gave it
    // (decision 1 of 2026-11-27).
    let selected_fg = if std::ptr::eq(fixed, &raw const THEMES[DEFAULT_DARK]) {
        fixed.background
    } else {
        ensure_contrast(fixed.background, fixed.accent, 4.5)
    };
    Theme {
        background: fixed.background,
        panel: fixed.panel,
        chrome: fixed.chrome,
        chrome_text: fixed.chrome_text,
        foreground: fixed.chrome_text,
        muted: fixed.muted,
        accent: fixed.accent,
        primary: fixed.primary,
        success: fixed.success,
        warning: fixed.warning,
        error: fixed.error,
        info: fixed.info,
        violet: fixed.violet,
        selected_bg: fixed.accent,
        selected_fg,
        ..followed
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

/// Moves `fg` toward `bg` by up to 40%, keeping WCAG AA contrast.
fn dimmed(fg: u32, bg: u32) -> u32 {
    [0.4, 0.3, 0.2, 0.1]
        .into_iter()
        .map(|amount| mix(fg, bg, amount))
        .find(|color| contrast_ratio(*color, bg) >= 4.5)
        .unwrap_or(fg)
}

/// Multiplies the HSL lightness of `color` by `factor`, as the `color` library's darken and lighten.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "channels stay in 0..=255; HSL names are conventional"
)]
fn scale_lightness(color: u32, factor: f32) -> u32 {
    let [r, g, b] = [16, 8, 0].map(|shift| ((color >> shift) & 0xff) as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = f32::midpoint(max, min);
    let delta = max - min;
    let (hue, saturation) = if delta == 0.0 {
        (0.0, 0.0)
    } else {
        let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
        let hue = if (max - r).abs() < f32::EPSILON {
            ((g - b) / delta).rem_euclid(6.0)
        } else if (max - g).abs() < f32::EPSILON {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        (hue, saturation)
    };
    let lightness = (lightness * factor).clamp(0.0, 1.0);
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let x = chroma * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let base = lightness - chroma / 2.0;
    [r, g, b]
        .iter()
        .zip([16, 8, 0])
        .map(|(value, shift)| (((value + base) * 255.0).round().clamp(0.0, 255.0) as u32) << shift)
        .fold(0, |acc, channel| acc | channel)
}

/// HSL lightness of `color`, in `0..=1`.
#[allow(clippy::cast_precision_loss, reason = "color channels are at most 255")]
fn hsl_lightness(color: u32) -> f32 {
    let channels = [16, 8, 0].map(|shift| ((color >> shift) & 0xff) as f32 / 255.0);
    let max = channels.iter().copied().fold(0.0, f32::max);
    let min = channels.iter().copied().fold(1.0, f32::min);
    f32::midpoint(max, min)
}

/// Moves only the HSL lightness of `color` (hue and saturation kept), darker on light `surfaces`
/// and lighter on dark ones, until it reaches `ratio` on every surface. A color that already
/// reads is kept.
fn readable_by_lightness(color: u32, surfaces: &[u32], ratio: f32) -> u32 {
    let reads = |candidate: u32| {
        surfaces
            .iter()
            .all(|surface| contrast_ratio(candidate, *surface) >= ratio)
    };
    let lightness = hsl_lightness(color);
    if reads(color) || lightness <= 0.0 {
        return color;
    }
    let darken = surfaces
        .first()
        .is_some_and(|surface| luminance(*surface) >= 0.5);
    let mut best = color;
    for step in 1..=200_u8 {
        let target = if darken {
            lightness * (1.0 - f32::from(step) / 200.0)
        } else {
            lightness + (1.0 - lightness) * f32::from(step) / 200.0
        };
        best = scale_lightness(color, target / lightness);
        if reads(best) {
            break;
        }
    }
    best
}

/// Moves `fg` toward white or black until it reaches `ratio` against `bg`, as Tabby's minimum
/// contrast ratio. Text already readable, a ratio of 1 and hidden text (`fg == bg`) are kept.
#[must_use]
pub fn ensure_contrast(fg: u32, bg: u32, ratio: f32) -> u32 {
    if ratio <= 1.0 || fg == bg || contrast_ratio(fg, bg) >= ratio {
        return fg;
    }
    let toward = |target: u32| {
        let mut best = fg;
        for step in 1..=10_u8 {
            let candidate = mix(fg, target, f32::from(step) / 10.0);
            best = candidate;
            if contrast_ratio(candidate, bg) >= ratio {
                break;
            }
        }
        best
    };
    // Dark backgrounds lighten the text first, light ones darken it.
    let (first, second) = if luminance(bg) < 0.5 {
        (0xff_ffff, 0x00_0000)
    } else {
        (0x00_0000, 0xff_ffff)
    };
    let preferred = toward(first);
    if contrast_ratio(preferred, bg) >= ratio {
        return preferred;
    }
    let other = toward(second);
    if contrast_ratio(other, bg) > contrast_ratio(preferred, bg) {
        other
    } else {
        preferred
    }
}

/// WCAG contrast ratio between two colors.
#[must_use]
pub fn contrast_ratio(fg: u32, bg: u32) -> f32 {
    let (a, b) = (luminance(fg), luminance(bg));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
