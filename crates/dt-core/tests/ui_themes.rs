//! Custom UI themes read from `<config dir>/themes/*.toml`.
#![allow(clippy::unwrap_used)]

use dt_core::schemes::find_scheme;
use dt_core::theme::{UiTheme, dark_base, light_base, ui_theme};
use dt_core::ui_themes::load_ui_themes;
use std::path::{Path, PathBuf};

/// A fresh directory per test, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("dt-ui-themes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, file: &str, text: &str) -> &Self {
        std::fs::write(self.0.join(file), text).unwrap();
        self
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FOREST: &str = r##"version = 1
name = "Forest"
background = "#102010"
panel = "#1A2E1A"
chrome = "#081008"
chrome_text = "#9FB59F"
muted = "#7A907A"
accent = "#E0C060"
"##;

#[test]
fn theme_file_loads() {
    let dir = Dir::new("loads");
    dir.write("forest.toml", FOREST);
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        themes,
        [UiTheme {
            name: "Forest".to_owned(),
            background: 0x10_20_10,
            panel: 0x1A_2E_1A,
            chrome: 0x08_10_08,
            chrome_text: 0x9F_B5_9F,
            muted: 0x7A_90_7A,
            accent: 0xE0_C0_60,
            ..dark_base().clone()
        }]
    );
}

#[test]
fn missing_directory_gives_two_empty_lists() {
    let dir = std::env::temp_dir().join(format!("dt-ui-themes-none-{}", std::process::id()));
    let (themes, errors) = load_ui_themes(&dir);
    assert!(themes.is_empty(), "{themes:?}");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn broken_file_is_reported_and_others_load() {
    let dir = Dir::new("broken");
    dir.write("forest.toml", FOREST)
        .write(
            "bad-color.toml",
            "version = 1\nname = \"Bad color\"\nchrome = \"#12345\"\n",
        )
        .write("bad-toml.toml", "version = = 1\n")
        .write("notes.txt", "not a theme");
    let (themes, errors) = load_ui_themes(dir.path());
    let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Forest"]);
    let mut files: Vec<PathBuf> = errors.iter().map(|e| e.file.clone()).collect();
    files.sort();
    assert_eq!(
        files,
        [
            dir.path().join("bad-color.toml"),
            dir.path().join("bad-toml.toml")
        ]
    );
    let color = errors
        .iter()
        .find(|e| e.file.ends_with("bad-color.toml"))
        .unwrap();
    assert!(color.message.contains("chrome"), "{}", color.message);
    assert!(errors.iter().all(|e| !e.message.is_empty()));
}

#[test]
fn missing_tokens_take_the_base() {
    let dir = Dir::new("base");
    dir.write(
        "light.toml",
        "version = 1\nname = \"Mine\"\nbase = \"light\"\naccent = \"#ff0000\"\n",
    )
    .write("dark.toml", "version = 1\nname = \"Dark mine\"\n");
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    let light = light_base();
    assert_eq!(light.name, "Light Raccoon");
    let dark = dark_base();
    // Sorted by name: "Dark mine" before "Mine".
    assert_eq!(
        themes,
        [
            UiTheme {
                name: "Dark mine".to_owned(),
                ..dark.clone()
            },
            UiTheme {
                name: "Mine".to_owned(),
                accent: 0xFF_00_00,
                ..light.clone()
            },
        ]
    );
}

#[test]
fn unknown_version_is_refused() {
    let dir = Dir::new("version");
    dir.write("future.toml", &FOREST.replace("version = 1", "version = 2"))
        .write("none.toml", &FOREST.replace("version = 1\n", ""));
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(themes.is_empty(), "{themes:?}");
    assert_eq!(errors.len(), 2, "{errors:?}");
}

#[test]
fn terminal_colors_are_not_theme_keys() {
    let dir = Dir::new("terminal");
    dir.write(
        "terminal.toml",
        &format!("{FOREST}terminal_background = \"#000000\"\n"),
    );
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(themes.is_empty(), "{themes:?}");
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("terminal_background"));
}

#[test]
fn custom_name_wins_over_builtin() {
    let dir = Dir::new("wins");
    dir.write("dusk.toml", &FOREST.replace("Forest", "Dusk"));
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    let scheme = find_scheme("Tabby Default").unwrap();
    let theme = ui_theme("Dusk", &themes, scheme, true);
    assert_eq!(theme.chrome, 0x08_10_08);
    assert_eq!(theme.accent, 0xE0_C0_60);
    // The terminal keeps the scheme's colors.
    assert_eq!(theme.terminal_background, scheme.background);
    assert_eq!(theme.ansi, scheme.ansi);
}

#[test]
fn theme_file_without_semantic_keys_loads() {
    let dir = Dir::new("semantic");
    dir.write("forest.toml", FOREST).write(
        "paper.toml",
        "version = 1\nname = \"Paper\"\nbase = \"light\"\nchrome = \"#FAFAFA\"\n",
    );
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    let semantic = |t: &UiTheme| [t.primary, t.success, t.warning, t.error, t.info];
    // Forest has no base: the five keys come from Dusk Raccoon; Paper's from Light Raccoon.
    assert_eq!(
        semantic(&themes[0]),
        [0x4E_A8_DE, 0x6E_E7_B7, 0xFC_D3_4D, 0xF8_71_71, 0x7D_D3_FC]
    );
    assert_eq!(
        semantic(&themes[1]),
        [0x11_3E_5D, 0x11_7B_38, 0xA1_58_04, 0xDC_26_26, 0x02_84_C7]
    );
}

#[test]
fn semantic_keys_and_text_muted_load() {
    let dir = Dir::new("keys");
    dir.write(
        "mine.toml",
        "version = 1\nname = \"Mine\"\nprimary = \"#010203\"\nsuccess = \"#040506\"\n\
         warning = \"#070809\"\nerror = \"#0A0B0C\"\ninfo = \"#0D0E0F\"\ntext_muted = \"#101112\"\n",
    )
    .write(
        "old.toml",
        "version = 1\nname = \"Old\"\nmuted = \"#202122\"\n",
    )
    .write("bad.toml", "version = 1\nname = \"Bad\"\nerror = \"red\"\n");
    let (themes, errors) = load_ui_themes(dir.path());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("error"), "{}", errors[0].message);
    let mine = themes.iter().find(|t| t.name == "Mine").unwrap();
    assert_eq!(
        [
            mine.primary,
            mine.success,
            mine.warning,
            mine.error,
            mine.info,
            mine.muted
        ],
        [
            0x01_02_03, 0x04_05_06, 0x07_08_09, 0x0A_0B_0C, 0x0D_0E_0F, 0x10_11_12
        ]
    );
    let old = themes.iter().find(|t| t.name == "Old").unwrap();
    assert_eq!(old.muted, 0x20_21_22);
}

#[test]
fn violet_key_loads_and_defaults_to_the_base() {
    let dir = Dir::new("violet");
    dir.write(
        "mine.toml",
        "version = 1\nname = \"Mine\"\nviolet = \"#123456\"\n",
    )
    .write(
        "paper.toml",
        "version = 1\nname = \"Paper\"\nbase = \"light\"\n",
    )
    .write(
        "system.toml",
        "version = 1\nname = \"Follow the system theme\"\n",
    );
    let (themes, errors) = load_ui_themes(dir.path());
    // The name of a dropdown entry is refused, as "Follow the color scheme" is.
    assert_eq!(errors.len(), 1, "{errors:?}");
    let mine = themes.iter().find(|t| t.name == "Mine").unwrap();
    assert_eq!(mine.violet, 0x12_34_56);
    let paper = themes.iter().find(|t| t.name == "Paper").unwrap();
    assert_eq!(paper.violet, light_base().violet);
}

// The in-app theme editor (Settings > Window > Theme, "Customize…").

use dt_core::theme::{FOLLOW_SCHEME, FOLLOW_SYSTEM, Theme, ThemeColor, builtin_ui_themes};
use dt_core::ui_themes::{
    ThemeDraft, copy_name, delete_ui_theme, forget_theme, parse_theme_hex, parse_ui_theme,
    rename_theme, select_theme, theme_file_text, with_preview,
};

fn builtin(name: &str) -> &'static UiTheme {
    builtin_ui_themes().iter().find(|t| t.name == name).unwrap()
}

#[test]
fn theme_file_round_trips_every_color() {
    let mut theme = builtin("Charcoal").clone();
    theme.name = "Round \"trip\"".to_owned();
    theme.chrome = 0x01_02_03;
    let text = theme_file_text(&theme);
    assert!(text.starts_with("version = 1\n"), "{text}");
    for key in [
        "name",
        "base",
        "background",
        "panel",
        "chrome",
        "chrome_text",
        "text_muted",
        "accent",
        "primary",
        "success",
        "warning",
        "error",
        "info",
        "violet",
    ] {
        assert!(
            text.contains(&format!("\n{key} = ")),
            "{key} missing:\n{text}"
        );
    }
    assert_eq!(parse_ui_theme(&text), Ok(theme));
}

#[test]
fn a_custom_theme_starts_from_any_theme() {
    // A built-in theme is never edited in place: the editor makes a named copy.
    let warm = builtin("Warm Paper");
    let draft = ThemeDraft::copy_of(warm, &[]);
    assert_eq!(draft.theme.name, "Warm Paper copy");
    assert_eq!(draft.editing, None);
    assert_eq!(draft.theme.accent, warm.accent);
    // A custom theme is edited as it is.
    let mut forest = warm.clone();
    forest.name = "Forest".to_owned();
    let draft = ThemeDraft::edit(&forest);
    assert_eq!(draft.editing.as_deref(), Some("Forest"));
    assert_eq!(draft.theme, forest);
    // The current resolved look, here following a light scheme.
    let scheme = dt_core::schemes::find_scheme("Tabby Default Light").unwrap();
    let resolved = Theme::dusk().with_scheme(scheme);
    let current = UiTheme::from_resolved(FOLLOW_SCHEME, &resolved);
    assert_eq!(current.background, resolved.background);
    assert_eq!(current.panel, resolved.panel);
    assert_eq!(current.chrome_text, resolved.foreground);
    assert_eq!(current.muted, resolved.muted);
    assert_eq!(current.violet, resolved.violet);
    let draft = ThemeDraft::copy_of(&current, &["Follow the color scheme copy"]);
    assert_eq!(draft.theme.name, "Follow the color scheme copy 2");
}

#[test]
fn each_color_is_edited_by_hex() {
    let mut draft = ThemeDraft::copy_of(builtin("Dusk Raccoon"), &[]);
    assert_eq!(ThemeColor::ALL.len(), 11);
    for (index, color) in ThemeColor::ALL.into_iter().enumerate() {
        let value = 0x10_20_30 + u32::try_from(index).unwrap();
        draft.set_hex(color, &format!("#{value:06x}")).unwrap();
        assert_eq!(color.get(&draft.theme), value, "{color:?}");
    }
    // The owner's background is also the tab bar and title bar; the text is the chrome text.
    assert_eq!(draft.theme.chrome, draft.theme.background);
    assert_eq!(draft.theme.panel, ThemeColor::Surface.get(&draft.theme));
    assert_eq!(draft.theme.chrome_text, ThemeColor::Text.get(&draft.theme));
    assert_eq!(draft.theme.muted, ThemeColor::TextMuted.get(&draft.theme));
    // Without the `#`, and in capitals, as the tab color picker takes it.
    draft.set_hex(ThemeColor::Accent, "ABCDEF").unwrap();
    assert_eq!(draft.theme.accent, 0xAB_CD_EF);
}

#[test]
fn invalid_hex_is_refused() {
    let mut draft = ThemeDraft::copy_of(builtin("Focus Light"), &[]);
    let before = draft.theme.clone();
    for text in ["", "#12345", "#1234567", "12345G", "red", "#12 456", "#abc"] {
        assert!(parse_theme_hex(text).is_err(), "{text:?}");
        assert!(
            draft.set_hex(ThemeColor::Primary, text).is_err(),
            "{text:?}"
        );
    }
    assert_eq!(draft.theme, before);
    assert_eq!(parse_theme_hex(" #a1B2c3 "), Ok(0xA1_B2_C3));
}

#[test]
fn contrast_is_reported_per_color() {
    // Dusk Term's accent is 1.58:1 on its surface: shown as low, never blocked.
    let dusk = builtin("Dusk Term");
    let accent = ThemeColor::Accent.contrast(dusk);
    assert!((1.5..1.7).contains(&accent), "{accent}");
    let light = builtin("Light Raccoon");
    for color in [
        ThemeColor::Background,
        ThemeColor::Text,
        ThemeColor::TextMuted,
        ThemeColor::Success,
        ThemeColor::Warning,
        ThemeColor::Violet,
    ] {
        assert!(color.contrast(light) >= 4.5, "{color:?}");
    }
    // A surface is measured with the text drawn on it.
    let mut draft = ThemeDraft::copy_of(light, &[]);
    draft.set_hex(ThemeColor::Surface, "#0F2537").unwrap();
    assert!(ThemeColor::Surface.contrast(&draft.theme) < 1.1);
}

#[test]
fn save_writes_a_valid_theme_file() {
    let dir = Dir::new("editor-save");
    let mut draft = ThemeDraft::copy_of(builtin("Warm Paper"), &[]);
    draft.set_hex(ThemeColor::Background, "#FAFAF0").unwrap();
    let file = draft.save(&dir.path().join("themes"), &[]).unwrap();
    assert_eq!(file.file_name().unwrap(), "warm-paper-copy.toml");
    assert_eq!(draft.editing.as_deref(), Some("Warm Paper copy"));
    let (themes, errors) = load_ui_themes(&dir.path().join("themes"));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(themes, [draft.theme.clone()]);
    // Light themes name their base, so colors added later come from Light Raccoon.
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("base = \"light\""), "{text}");
    // No temporary file is left beside it.
    assert_eq!(
        std::fs::read_dir(dir.path().join("themes"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn names_of_builtin_and_other_themes_are_refused() {
    let dir = Dir::new("editor-names");
    let custom = vec!["Forest".to_owned()];
    for name in [
        "",
        "  ",
        "Warm Paper",
        FOLLOW_SCHEME,
        FOLLOW_SYSTEM,
        "Forest",
    ] {
        let mut draft = ThemeDraft::copy_of(builtin("Charcoal"), &[]);
        draft.theme.name = name.to_owned();
        assert!(draft.save(dir.path(), &custom).is_err(), "{name:?}");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    // Editing Forest keeps its own name.
    let mut forest = builtin("Charcoal").clone();
    forest.name = "Forest".to_owned();
    let mut draft = ThemeDraft::edit(&forest);
    assert!(draft.save(dir.path(), &custom).is_ok());
}

#[test]
fn rename_replaces_the_file() {
    let dir = Dir::new("editor-rename");
    let mut draft = ThemeDraft::copy_of(builtin("Deep Raccoon"), &[]);
    let first = draft.save(dir.path(), &[]).unwrap();
    draft.theme.name = "Night Shift".to_owned();
    let names = vec!["Deep Raccoon copy".to_owned()];
    let second = draft.save(dir.path(), &names).unwrap();
    assert!(!first.exists());
    assert_eq!(second.file_name().unwrap(), "night-shift.toml");
    let (themes, _) = load_ui_themes(dir.path());
    assert_eq!(themes.len(), 1);
    assert_eq!(themes[0].name, "Night Shift");
    assert_eq!(draft.editing.as_deref(), Some("Night Shift"));
}

#[test]
fn a_file_of_another_theme_is_not_overwritten() {
    let dir = Dir::new("editor-clash");
    // forest.toml holds "Old Forest": a new "Forest" gets forest-2.toml.
    dir.write("forest.toml", "version = 1\nname = \"Old Forest\"\n");
    let mut draft = ThemeDraft::copy_of(builtin("Charcoal"), &[]);
    draft.theme.name = "Forest".to_owned();
    let file = draft.save(dir.path(), &["Old Forest".to_owned()]).unwrap();
    assert_eq!(file.file_name().unwrap(), "forest-2.toml");
    assert_eq!(load_ui_themes(dir.path()).0.len(), 2);
}

#[test]
fn duplicate_and_delete() {
    let dir = Dir::new("editor-delete");
    let mut draft = ThemeDraft::copy_of(builtin("Focus Dark"), &[]);
    draft.save(dir.path(), &[]).unwrap();
    let copy = draft.duplicate(&["Focus Dark copy"]);
    assert_eq!(copy.theme.name, "Focus Dark copy 2");
    assert_eq!(copy.editing, None);
    assert_eq!(copy.theme.background, draft.theme.background);
    assert_eq!(
        copy_name("Forest", &["Forest copy", "Forest copy 2"]),
        "Forest copy 3"
    );
    let removed = delete_ui_theme(dir.path(), "Focus Dark copy").unwrap();
    assert!(!removed.exists());
    assert_eq!(load_ui_themes(dir.path()).0.len(), 0);
    assert!(delete_ui_theme(dir.path(), "Focus Dark copy").is_err());
}

#[test]
fn preview_shows_the_draft_over_the_saved_theme() {
    let scheme = dt_core::schemes::find_scheme("Dusk").unwrap();
    let mut saved = builtin("Charcoal").clone();
    saved.name = "Mine".to_owned();
    let mut draft = ThemeDraft::edit(&saved);
    draft.set_hex(ThemeColor::Background, "#300000").unwrap();
    let custom = with_preview(std::slice::from_ref(&saved), &draft);
    let shown = ui_theme(&draft.theme.name, &custom, scheme, true);
    assert_eq!(shown.background, 0x30_00_00);
    assert_eq!(custom.len(), 1);
    // A renamed draft hides the theme it came from.
    draft.theme.name = "Mine 2".to_owned();
    let custom = with_preview(std::slice::from_ref(&saved), &draft);
    assert!(custom.iter().all(|theme| theme.name != "Mine"));
}

#[test]
fn the_configuration_follows_save_rename_and_delete() {
    let mut appearance = dt_config::Appearance::default();
    // Saving selects the theme.
    select_theme(&mut appearance, "Mine", true);
    assert_eq!(appearance.theme, "Mine");
    // While following the system, the dark or light slot takes it instead.
    appearance.theme = FOLLOW_SYSTEM.to_owned();
    select_theme(&mut appearance, "Mine Light", false);
    assert_eq!(appearance.theme, FOLLOW_SYSTEM);
    assert_eq!(appearance.light_theme, "Mine Light");
    select_theme(&mut appearance, "Mine", true);
    assert_eq!(appearance.dark_theme, "Mine");
    rename_theme(&mut appearance, "Mine", "Ours");
    assert_eq!(appearance.dark_theme, "Ours");
    forget_theme(&mut appearance, "Ours");
    let defaults = dt_config::Appearance::default();
    assert_eq!(appearance.dark_theme, defaults.dark_theme);
    assert_eq!(appearance.light_theme, "Mine Light");
    appearance.theme = "Mine Light".to_owned();
    forget_theme(&mut appearance, "Mine Light");
    assert_eq!(appearance.theme, defaults.theme);
}
